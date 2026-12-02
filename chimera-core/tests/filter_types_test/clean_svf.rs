// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn tan_accurate_beats_fast_tan_everywhere_and_is_tight_to_10k() {
    let mut f = 1000.0f32;
    while f <= 20_000.0 {
        let x = f / FS;
        let want = (core::f64::consts::PI * f64::from(x)).tan();
        let acc = (f64::from(tan_accurate(x)) - want).abs();
        let fast = (f64::from(fast_tan(core::f32::consts::PI * x)) - want).abs();
        // Both round to f32: a tie at low f is a few ulps either way.
        let ulps = 4.0 * f64::from(f32::EPSILON) * want;
        assert!(acc <= fast + ulps, "{f} Hz: {acc} vs fast_tan's {fast}");
        if f <= 10_000.0 {
            assert!(acc / want <= 1e-3, "{f} Hz: relative {}", acc / want);
        }
        if f == 15_000.0 || f == 20_000.0 {
            println!(
                "{f} Hz: tan_accurate {:.2e}, fast_tan {:.2e} relative",
                acc / want,
                fast / want
            );
        }
        f += 500.0;
    }
    // stmlib's ACCURATE itself, evaluated in f64 from `filter.h`, where its
    // highest terms weigh most.
    let stmlib = (20_000.0 / FS, 3.137_498f32);
    assert!((tan_accurate(stmlib.0) - stmlib.1).abs() < 1e-5);
}

#[test]
fn g_of_clamps_at_0_497() {
    assert_eq!(g_of(30_000.0, FS), tan_accurate(0.497));
    assert_eq!(g_of(FS / 2.0, FS), tan_accurate(0.497));
    let mut prev = 0.0f32;
    for hz in 20..=SR / 2 {
        let g = g_of(hz as f32, FS);
        assert!(g.is_finite() && g >= prev, "{hz} Hz: {g} after {prev}");
        prev = g;
    }
}

/// `(cutoff, RES)` for block b through `Clean`, and through `clean_ref`
/// with the ramps' `g`, `k` and trim per sample: max |y − y_ref| / max |y_ref|.
fn jump_error(mode: FilterMode, blocks: &[(f32, f32)]) -> f64 {
    let mut p = FilterParams::default();
    assert!(p.set_mode(mode));
    let x = saw(blocks.len() * BLOCK_SIZE);
    let mut f = Clean::new();
    let (mut y, mut g, mut k, mut t) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (b, &(fc, res)) in blocks.iter().enumerate() {
        (p.cutoff, p.resonance) = (fc, res);
        let mut buf: [f32; BLOCK_SIZE] = x[b * BLOCK_SIZE..][..BLOCK_SIZE].try_into().unwrap();
        f.process(&mut buf, &p, SR, &FilterMods::NONE);
        y.extend_from_slice(&buf);
        let (from, from_res) = blocks[b.saturating_sub(1)];
        g.extend(g_track(from.into(), fc.into(), FS.into()));
        let (k0, k1) = (clean_k(from_res), clean_k(res));
        k.extend(ramp_track(k0, k1));
        // The trim ramps across the block as `k` does, end to end; in LP4's
        // open band it is the damped `k`'s.
        t.extend(ramp_track(trim_ref(mode, k0), trim_ref(mode, k1)));
    }
    // LP4's open top (private #695): each sample's `g` lifted, `k` damped toward
    // RES 0's, its dry weighed in.
    let open = mode == FilterMode::Lp24;
    let w: Vec<f64> = if open {
        let mut w = vec![0.0; g.len()];
        for i in 0..g.len() {
            let u = open_u(g[i], FS.into());
            if u > 0.0 {
                (g[i], w[i]) = open_top_ref(g[i], u, FS.into());
                let open = f64::from(chimera_core::dsp::filter::clean::OpenTop::K_OPEN);
                k[i] = k[i].max(k[i] + (open - k[i]) * u);
                t[i] = f64::from(trim_ref(mode, k[i] as f32));
            }
        }
        w
    } else {
        vec![0.0; g.len()]
    };
    let r: Vec<f64> = clean_ref(&x, &g, &k, &t, mode)
        .iter()
        .zip(&x)
        .zip(&w)
        .map(|((&y, &x), &w)| y * (1.0 - w) + f64::from(x) * w)
        .collect();
    let peak = r.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    let err = y
        .iter()
        .zip(&r)
        .fold(0.0f64, |m, (&a, b)| m.max((f64::from(a) - b).abs()));
    err / peak
}

const JUMP_MODES: [FilterMode; 7] = [
    FilterMode::Lp6,
    FilterMode::Lp12,
    FilterMode::Lp24,
    FilterMode::Bp24,
    FilterMode::Hp24,
    FilterMode::Notch,
    FilterMode::Phaser,
];

#[test]
fn clean_one_block_jumps_match_the_exact_reference_at_res_0() {
    let held = |a: f32, b: f32| -> Vec<(f32, f32)> { [[(a, 0.0); 6], [(b, 0.0); 6]].concat() };
    // ENV 1 → CUTOFF at +100 % from 100 Hz, its 1 ms attack starting at
    // block 4, read per block as the voice does.
    let env: Vec<(f32, f32)> = (0..12usize)
        .map(|b| {
            let t = (b.saturating_sub(4) * BLOCK_SIZE) as f32 / (0.001 * FS);
            (routed_cutoff(100.0, t.min(1.0)), 0.0)
        })
        .collect();
    for mode in JUMP_MODES {
        for (name, cutoff) in [
            ("100 → 20k", held(100.0, 20_000.0)),
            ("20k → 100", held(20_000.0, 100.0)),
            ("ENV", env.clone()),
        ] {
            let e = jump_error(mode, &cutoff);
            assert!(e <= 1e-3, "{mode:?} {name}: {e:.2e}");
        }
    }
}

/// RES 0 → 0.9 → 0.2 in single blocks at a held 2 kHz: `k` ramps across
/// each, as `g` does.
#[test]
fn clean_res_jumps_match_the_exact_reference() {
    let blocks: Vec<(f32, f32)> = [0.0f32, 0.9, 0.2]
        .iter()
        .flat_map(|&res| [(2000.0, res); 4])
        .collect();
    for mode in JUMP_MODES {
        let e = jump_error(mode, &blocks);
        assert!(e <= 1e-3, "{mode:?}: {e:.2e}");
    }
}

#[test]
fn clean_k_law_has_its_onset_at_0_95() {
    assert_eq!(clean_k(0.0), 2.0);
    assert!(clean_k(0.95).abs() < 1e-6, "{}", clean_k(0.95));
    assert!((clean_k(1.0) + 0.10526).abs() < 1e-4, "{}", clean_k(1.0));
    // No divide nears zero, even at RES 1 (spec § CLEAN's DSP).
    let k = clean_k(1.0);
    for hz in 20..=SR / 2 {
        let g = g_of(hz as f32, FS);
        assert!(1.0 + k * g + g * g >= 0.997, "{hz} Hz");
    }
    // The second stage never oscillates on its own.
    assert!((clean_k2(clean_k(1.0)) - 0.17368).abs() < 1e-4);
    assert!((clean_k2(2.0) - 2.7).abs() < 1e-6);
    assert_eq!(clean_k2(-1.0), 0.1);
}

/// 1 down to `k = 0.5`, then linear to the mode's own trim at `k = 0`, held
/// below.
#[test]
fn clean_trim_ramps_with_k() {
    for mode in OSC_MODES {
        let osc = trim(mode, 0.0);
        // NOTCH1's ¼ HP keeps its ring the quietest: 0.63.
        assert!(osc > 0.1 && osc < 0.7, "{mode:?}: {osc}");
        assert_eq!(trim(mode, 0.5), 1.0);
        assert_eq!(trim(mode, 2.0), 1.0);
        assert_eq!(trim(mode, clean_k(1.0)), osc);
        assert!((trim(mode, 0.25) - (1.0 + osc) / 2.0).abs() < 1e-6);
    }
    // NOTCH2's is its output scale, `√(1 − 0.7·RES)·½`.
    assert_eq!(trim(FilterMode::Phaser, clean_k(0.0)), 0.5);
    assert!((trim(FilterMode::Phaser, clean_k(1.0)) - 0.5 * 0.3f32.sqrt()).abs() < 1e-6);
}

/// RES 1 from one impulse, read over 0.5 s after 0.25 s.
fn oscillation(mode: FilterMode, fc: f32) -> Vec<f32> {
    let n = (0.75 * FS) as usize;
    render(mode, fc, 1.0, n, impulse).split_off((0.25 * FS) as usize)
}

#[test]
fn clean_self_oscillates_in_band_and_tracks_1v_oct() {
    let (lo, hi) = OSC_BAND_DB;
    for mode in OSC_MODES {
        // 100 Hz to 6.4 kHz in octaves, and 8 kHz.
        let freqs = (0..7).map(|o| 100.0 * (1 << o) as f32).chain([8000.0]);
        let levels: Vec<(f32, f32, f32)> = freqs
            .map(|fc| {
                let y = oscillation(mode, fc);
                let level = rms_db(&y);
                let wobble = y
                    .chunks(4800)
                    .map(|w| (rms_db(w) - level).abs())
                    .fold(0.0f32, f32::max);
                (fc, level, wobble)
            })
            .collect();
        println!("{mode:?} RES 1 (Hz, dBFS, ±dB): {levels:.2?}");
        for (fc, level, wobble) in levels {
            assert!(wobble <= 1.0, "{mode:?} {fc} Hz: ±{wobble:.2} dB");
            assert!(
                level > lo && level < hi && level < 0.0,
                "{mode:?} {fc} Hz: {level:.2} dBFS"
            );
        }
        // FM2 (NOTE → CUTOFF) at +100 %: C2..C6 from FREQ at C4, two bases.
        for base in [261.626f32, 1250.0] {
            let mut last: Option<f64> = None;
            for note in (36..=84).step_by(12) {
                let fc = routed_cutoff(base, (note as f32 - 60.0) / 120.0);
                let want = f64::from(base) * 2f64.powf((note as f64 - 60.0) / 12.0);
                if want > 5000.0 {
                    continue;
                }
                let f = pitch(&oscillation(mode, fc));
                let c = cents(f, want);
                assert!(
                    c.abs() <= 25.0,
                    "{mode:?} base {base} note {note}: {c:.1} cents"
                );
                if let Some(l) = last {
                    let o = cents(f, l) - 1200.0;
                    assert!(
                        o.abs() <= 10.0,
                        "{mode:?} base {base} note {note}: octave {o:.1} cents"
                    );
                }
                last = Some(f);
            }
        }
    }
}

#[test]
fn clean_onset_is_res_0_95() {
    let n = (1.1 * FS) as usize;
    let tail = (1.0 * FS) as usize;
    for mode in OSC_MODES {
        for fc in [250.0, 1000.0, 4000.0] {
            let at = |res: f32| {
                let y = render(mode, fc, res, n, impulse);
                let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                let late = y[tail..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
                20.0 * (late / peak).log10()
            };
            let (below, above) = (at(0.94), at(0.96));
            assert!(below < -60.0, "{mode:?} {fc} Hz RES 0.94: {below:.1} dB");
            assert!(above > -20.0, "{mode:?} {fc} Hz RES 0.96: {above:.1} dB");
        }
    }
}

/// CLEAN's output bound on every input, at every setting (spec test 8):
/// the grid's max, 10.39 (LP1 on the ±10 impulses), × 1.1. NOTCH2, ADR
/// 0096: was 13.8, from the old PHASER's 12.55 (the impulses, all-passed).
const CLEAN_BOUND: f32 = 11.43;
/// Its SVF states' bound, the same way: 3.50 × 1.1. Each is read through
/// `sat_c1`, so the loop never sees more than 1.5. NOTCH2, ADR 0096: was
/// 4.22, from the old PHASER's 3.84.
const CLEAN_STATE_BOUND: f32 = 3.85;
/// NOTCH2's all-pass and feedback states' bound on the static grid (held
/// FREQ and RES): 5.03 × 1.1. They are linear (unit-gain all-passes,
/// `fb ≤ 0.7`), so they scale with the ±10 impulses. Not a bound under
/// per-block FREQ toggles at RES 1, which reach 6.49 (Task 5's review).
const NOTCH2_STATE_BOUND: f32 = 5.54;

/// The RES 1 jumps' bound on the 0.8 saw: their max, 0.833, × 1.1. It was
/// 0.733 before LP1 and NOTCH1 joined (NOTCH1 passes the saw's low end).
const CLEAN_JUMP_BOUND: f32 = 0.92;

/// Task 2's one-block jumps at RES 1, where self-oscillation makes the
/// reference's relative error meaningless: bounded instead (spec test 4).
/// NOTCH2 never oscillates, so it is held to the reference.
#[test]
fn clean_res_1_one_block_jumps_stay_bounded() {
    let held = |a: f32, b: f32| -> Vec<f32> { [[a; 6], [b; 6]].concat() };
    let env: Vec<f32> = (0..12usize)
        .map(|b| {
            let t = (b.saturating_sub(4) * BLOCK_SIZE) as f32 / (0.001 * FS);
            routed_cutoff(100.0, t.min(1.0))
        })
        .collect();
    let mut max = 0.0f32;
    for mode in JUMP_MODES {
        for cutoffs in [held(100.0, 20_000.0), held(20_000.0, 100.0), env.clone()] {
            if mode == FilterMode::Phaser {
                let blocks: Vec<(f32, f32)> = cutoffs.iter().map(|&fc| (fc, 1.0)).collect();
                let e = jump_error(mode, &blocks);
                assert!(e <= 1e-3, "{mode:?}: {e:.2e}");
                continue;
            }
            let mut p = FilterParams::default();
            assert!(p.set_mode(mode));
            p.resonance = 1.0;
            let x = saw(cutoffs.len() * BLOCK_SIZE);
            let mut f = Clean::new();
            for (b, &fc) in cutoffs.iter().enumerate() {
                p.cutoff = fc;
                let mut buf: [f32; BLOCK_SIZE] =
                    x[b * BLOCK_SIZE..][..BLOCK_SIZE].try_into().unwrap();
                f.process(&mut buf, &p, SR, &FilterMods::NONE);
                for v in buf {
                    assert!(
                        v.is_finite() && v.abs() <= CLEAN_JUMP_BOUND,
                        "{mode:?}: {v}"
                    );
                    max = max.max(v.abs());
                }
            }
        }
    }
    println!("RES 1 jumps: max |y| {max}");
}

#[test]
fn clean_is_bounded_on_the_grid() {
    let (mut max, mut max_state, mut max_ap) = (0.0f32, 0.0f32, 0.0f32);
    for &mode in FilterKind::Svf.modes() {
        let mut mode_max = 0.0f32;
        for fi in 0..24 {
            let fc = 20.0 * 1000f32.powf(fi as f32 / 23.0);
            for ri in 0..=10 {
                let mut p = FilterParams::default();
                assert!(p.set_mode(mode));
                (p.cutoff, p.resonance) = (fc, ri as f32 / 10.0);
                for which in 0..5 {
                    let mut f = Clean::new();
                    for b in 0..20 {
                        let mut buf: [f32; BLOCK_SIZE] =
                            core::array::from_fn(|i| grid_input(which, b * BLOCK_SIZE + i));
                        f.process(&mut buf, &p, SR, &FilterMods::NONE);
                        for v in buf {
                            assert!(v.is_finite(), "{mode:?} {fc} RES {ri}: {v}");
                            mode_max = mode_max.max(v.abs());
                        }
                        let states = f.states();
                        assert!(states.iter().all(|s| s.is_finite()));
                        let m = |s: &[f32]| s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                        max_state = max_state.max(m(&states[..4]));
                        max_ap = max_ap.max(m(&states[4..]));
                    }
                }
            }
        }
        println!("grid {mode:?}: max |y| {mode_max}");
        max = max.max(mode_max);
    }
    println!("grid: max |y| {max}, max |state| {max_state}, NOTCH2's {max_ap}");
    assert!(max <= CLEAN_BOUND, "{max}");
    assert!(max_state <= CLEAN_STATE_BOUND, "{max_state}");
    assert!(max_ap <= NOTCH2_STATE_BOUND, "{max_ap}");
}

#[test]
fn clean_recovers_from_a_nan_block() {
    for &mode in FilterKind::Svf.modes() {
        let mut p = FilterParams::default();
        assert!(p.set_mode(mode));
        (p.cutoff, p.resonance) = (1000.0, 0.5);
        let mut f = Clean::new();
        f.process(&mut [f32::NAN; BLOCK_SIZE], &p, SR, &FilterMods::NONE);
        // Cleared: silence in, silence out.
        let mut quiet = [0.0f32; BLOCK_SIZE];
        f.process(&mut quiet, &p, SR, &FilterMods::NONE);
        assert!(quiet.iter().all(|&v| v == 0.0), "{mode:?}: {quiet:?}");
        let x = saw(2 * BLOCK_SIZE);
        let mut b = [0.0f32; BLOCK_SIZE];
        for c in x.chunks(BLOCK_SIZE) {
            b.copy_from_slice(c);
            f.process(&mut b, &p, SR, &FilterMods::NONE);
        }
        assert!(b.iter().all(|v| v.is_finite()), "{mode:?}: {b:?}");
        assert!(b.iter().any(|&v| v != 0.0), "{mode:?}");
    }
}
