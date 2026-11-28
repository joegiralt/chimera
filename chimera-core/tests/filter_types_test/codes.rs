// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// DIRTY's codes and labels, and the fallbacks (spec § 1): an unknown KIND
/// loads as CLEAN LP4; a MODE DIRTY lacks as its LP2; MODE 9 (HP12)
/// round-trips on DIRTY.
#[test]
fn unknown_codes_load_as_clean_lp4() {
    let k = FilterKind::Dirty;
    assert_eq!((k.disk_code(), k.disk_ident()), (6, "DIRTY"));
    assert_eq!(FilterKind::from_disk_code(6), Some(k));
    assert_eq!(k.modes(), DIRTY_MODES);
    assert_eq!(k.default_mode(), FilterMode::Lp12);
    assert_eq!(k.mode_labels(), ["LP2", "BP2", "HP2", "NOTCH1"]);
    let hp = FilterMode::Hp12;
    assert_eq!((hp.disk_code(), hp.disk_ident()), (9, "HP12"));
    assert_eq!(FilterMode::from_disk_code(9), Some(hp));
    assert!(!FilterKind::Svf.modes().contains(&hp));
    assert!(!FilterKind::K2040.modes().contains(&hp));

    let engine = (
        chimera_core::storage::RecordTag::Engine,
        vec![EngineType::Algo.disk_code()],
    );
    let load = |e: &[(u8, [u8; 4])]| {
        let block = (chimera_core::storage::RecordTag::Block, filter_payload(e));
        let f = decode(&sound_file(&[engine.clone(), block]))
            .unwrap()
            .params
            .filter;
        (f.kind(), f.mode())
    };
    let code = |c: u32| c.to_le_bytes();
    // KIND codes no kind has (1 is LADDER's): CLEAN at LP4, whatever MODE
    // says.
    for kind in [2, 3, 5, 7, 255, 1 << 20] {
        assert_eq!(
            load(&[(6, code(kind))]),
            (FilterKind::Svf, FilterMode::Lp24),
            "KIND {kind}"
        );
        assert_eq!(
            load(&[(6, code(kind)), (7, code(9))]),
            (FilterKind::Svf, FilterMode::Lp24),
            "KIND {kind} MODE 9"
        );
    }
    // DIRTY with a MODE it lacks (LP24, or none known): LP2.
    for mode in [2, 0, 5, 7, 8, 255] {
        assert_eq!(
            load(&[(6, code(6)), (7, code(mode))]),
            (FilterKind::Dirty, FilterMode::Lp12),
            "MODE {mode}"
        );
    }
    // Each of DIRTY's modes, MODE before KIND in the file too.
    for m in DIRTY_MODES {
        let c = code(u32::from(m.disk_code()));
        assert_eq!(load(&[(6, code(6)), (7, c)]), (k, m));
        assert_eq!(load(&[(7, c), (6, code(6))]), (k, m));
    }
    // And through a Sound's own encode.
    for m in DIRTY_MODES {
        let mut s = chimera_core::preset::Sound::init(EngineType::Algo);
        s.params.filter.set_kind(k);
        assert!(s.params.filter.set_mode(m));
        let d = decode(&encode(&s)).unwrap();
        assert!(d.bits_eq(&s), "{m:?}");
        assert_eq!((d.params.filter.kind(), d.params.filter.mode()), (k, m));
    }
}

/// A RES jump inside one block stays in Jury's region: at FREQ 20 kHz, RES
/// 0 → 0.9 → 0 a block at a time, a 0.1 sine stays a small signal. (`f` is
/// bounded at the block's larger `q` end; bounded at the new end alone the
/// ramp's line still clears the boundary for RES in 0..1 and FREQ to
/// 0.497·fs, touching it only at RES 0 → 0.59 there, so this can't tell
/// the two apart: the larger end is for taps, which leave the ramp.)
#[test]
fn dirty_res_jumps_stay_inside_jury() {
    for mode in DIRTY_MODES {
        let mut p = dirty(mode, 20_000.0, 0.0);
        let mut f = Dirty::new();
        let mut max = 0.0f32;
        for b in 0..40 {
            p.resonance = if (b / 4) % 2 == 1 { 0.9 } else { 0.0 };
            let mut buf: [f32; BLOCK_SIZE] = core::array::from_fn(|i| {
                0.1 * (core::f32::consts::TAU * 1000.0 * (b * BLOCK_SIZE + i) as f32 / FS).sin()
            });
            f.process(&mut buf, &p, SR, &FilterMods::NONE);
            max = buf.iter().fold(max, |m, v| m.max(v.abs()));
        }
        assert!(max < 0.25, "{mode:?}: {max}");
    }
}

/// LEVEL runs ahead of DIRTY as on CLEAN: ×2 at ¾ (+6 dB in the pass
/// band), its clipper lit past unity, and `Filter` reports it running.
#[test]
fn dirty_takes_level_and_its_clipper() {
    let sine = |i: usize| 0.1 * (core::f32::consts::TAU * 100.0 * i as f32 / FS).sin();
    let mut p = dirty(FilterMode::Lp12, 5000.0, 0.0);
    let n = (0.5 * FS) as usize;
    let half = mag_db(&render_filter(&p, n, sine)[n / 2..], 100.0, FS);
    p.level = 0.75;
    let three = mag_db(&render_filter(&p, n, sine)[n / 2..], 100.0, FS);
    assert!((three - half - 6.0206).abs() < 0.05, "{half} → {three}");
    p.level = 1.0;
    let mut f = Filter::new();
    let mut clip = 0.0f32;
    for b in 0..20 {
        let mut buf: [f32; BLOCK_SIZE] =
            core::array::from_fn(|i| grid_input(1, b * BLOCK_SIZE + i));
        clip = clip.max(f.process(&mut buf, &p, SR, &FilterMods::NONE).get());
    }
    assert!(clip > 0.5, "LED {clip}");
    assert!(f.level_running());
}

/// DIRTY's trims ramp with `q` as CLEAN's do with `k`: untouched for `q ≥
/// ½` (RES ≤ 0.71), the mode's trim at `q ≤ 0`, linear between; NOTCH1
/// untrimmed. `dirty_q` holds RES to 0..1 and a NaN to RES 0 (review F2).
#[test]
fn dirty_trim_ramps_with_q_and_q_is_sanitised() {
    for (mode, t) in [
        (FilterMode::Lp12, DIRTY_TRIM_LP2),
        (FilterMode::Bp12, DIRTY_TRIM_BP2),
        (FilterMode::Hp12, DIRTY_TRIM_HP2),
        (FilterMode::Notch, 1.0),
    ] {
        assert_eq!(dirty_trim(mode, 2.0), 1.0, "{mode:?}");
        assert_eq!(dirty_trim(mode, 0.5), 1.0, "{mode:?}");
        assert_eq!(dirty_trim(mode, 0.0), t, "{mode:?}");
        assert_eq!(dirty_trim(mode, dirty_q(1.0)), t, "{mode:?}");
        let mid = dirty_trim(mode, 0.25);
        assert!((mid - 0.5 * (1.0 + t)).abs() < 1e-6, "{mode:?}: {mid}");
    }
    assert_eq!(dirty_q(f32::NAN), dirty_q(0.0));
    assert_eq!(dirty_q(-3.0), 2.0);
    assert_eq!(dirty_q(7.0), dirty_q(1.0));
    // A NaN RES block leaves the next block's ramp clean.
    let mut f = Dirty::new();
    let mut p = dirty(FilterMode::Lp12, 1000.0, f32::NAN);
    let x = saw(2 * BLOCK_SIZE);
    let mut b = [0.0f32; BLOCK_SIZE];
    b.copy_from_slice(&x[..BLOCK_SIZE]);
    f.process(&mut b, &p, SR, &FilterMods::NONE);
    p.resonance = 0.0;
    let mut want = Dirty::new();
    let mut w = [0.0f32; BLOCK_SIZE];
    w.copy_from_slice(&x[..BLOCK_SIZE]);
    want.process(&mut w, &p, SR, &FilterMods::NONE);
    assert_eq!(b, w);
    b.copy_from_slice(&x[BLOCK_SIZE..]);
    w.copy_from_slice(&x[BLOCK_SIZE..]);
    f.process(&mut b, &p, SR, &FilterMods::NONE);
    want.process(&mut w, &p, SR, &FilterMods::NONE);
    assert_eq!(b, w);
}

/// The trim ramps across the block, never snaps: RES 0.7 → 0.94 (trim 1 →
/// about 0.57) under a 50 Hz sine in LP2's pass band moves the output by
/// no more a sample than the sine itself does, where a snapped trim steps
/// it by about 0.1.
#[test]
fn dirty_trim_never_snaps() {
    let mut p = dirty(FilterMode::Lp12, 2000.0, 0.7);
    let mut f = Dirty::new();
    let sine = |i: usize| 0.5 * (core::f32::consts::TAU * 50.0 * i as f32 / FS).sin();
    let (mut last, mut steady, mut jump) = (0.0f32, 0.0f32, 0.0f32);
    for b in 0..40 {
        if b == 30 {
            p.resonance = 0.94;
        }
        let mut buf: [f32; BLOCK_SIZE] = core::array::from_fn(|i| sine(b * BLOCK_SIZE + i));
        f.process(&mut buf, &p, SR, &FilterMods::NONE);
        for v in buf {
            let d = (v - last).abs();
            if (20..30).contains(&b) {
                steady = steady.max(d);
            } else if b >= 30 {
                jump = jump.max(d);
            }
            last = v;
        }
    }
    println!("DIRTY trim: steady step {steady:.4}, across the RES move {jump:.4}");
    assert!(jump <= 1.5 * steady, "{jump} against {steady}");
}

/// The 2040's one mode can't change, so KIND's band names it (layout A,
/// ADR 0155; the `flt_2040_kind` screen golden draws it); the others have
/// a MODE cell.
#[test]
fn the_2040s_kind_band_names_its_mode() {
    use chimera_core::ui::filter_panel::kind_note;
    assert_eq!(kind_note(FilterKind::K2040), Some("4-POLE LP"));
    for k in [FilterKind::Svf, FilterKind::Dirty, FilterKind::Ladder] {
        assert_eq!(kind_note(k), None, "{k:?}");
    }
}

/// LEVEL reads INPUT LEVEL, INPUT on its cell and column (ADR 0155); its
/// ident stays.
#[test]
fn level_is_input_level() {
    let s = chimera_core::block::find_spec(&FILTER_SPECS, FilterParams::LEVEL).unwrap();
    assert_eq!(
        (s.label, s.short, s.ident),
        ("INPUT LEVEL", Some("INPUT"), "LEVEL")
    );
}
