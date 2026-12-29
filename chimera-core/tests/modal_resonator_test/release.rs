// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// private #51: note-off on every model, the DC blocker in place, passes the click
/// detector from a block before it on (F6: the bank's strike is not the
/// subject), and does not cut: the level just after it keeps half the
/// level just before, which the detector's absolute threshold misses at a
/// voice's level. The instant buffer scaling this replaces kept 9 to 29 %
/// and stepped the ring's DC (Task 2's carry); a 5 ms ramp barely starts.
#[test]
fn release_does_not_click() {
    let half = SR as usize / BLOCK_SIZE / 2;
    let off = half * BLOCK_SIZE;
    for mode in MODES {
        let mut p = ParamSnapshot::for_engine(EngineType::Modal);
        p.modal_mut().expect("a MODAL Sound").mode = mode;
        let (out, _) = play_released(&p, &p, (60, 127), half, half);
        let release = &out[off - BLOCK_SIZE..];
        assert!(
            clicks(release).is_empty(),
            "{mode:?}: {:?}",
            clicks(release)
        );
        let kept = common::rms(&out[off..off + CUT_W]) / common::rms(&out[off - CUT_W..off]);
        assert!(kept > 0.5, "{mode:?}: note-off keeps {kept}");
    }
}

/// private #206: Bowed G1 sounds in its first block and is not freed while bowed.
#[test]
fn bowed_low_notes_sound() {
    let mut p = ParamSnapshot::for_engine(EngineType::Modal);
    p.modal_mut().expect("a MODAL Sound").mode = ResonatorMode::Bowed;
    let mut rig = Rig::new(SR);
    let mods = ModState::new();
    rig.note_on(MidiNote::new(31).unwrap(), Velocity::new(100).unwrap(), &p);
    let mut block = [0.0; BLOCK_SIZE];
    let blocks = 2 * SR as usize / BLOCK_SIZE;
    for b in 0..blocks {
        rig.render(&mut block, &p, &mods);
        if b == 0 {
            assert!(common::peak(&block) > 1e-3, "silent first block");
        }
        assert!(rig.is_active(), "freed at block {b}");
    }
    assert!(common::peak(&block) > 1e-3, "silent last block");
}

/// The sitar rule (ADR 0054): a released SYMP note's halo rings
/// out on its own decay, after the main string has died, and the voice
/// keeps it until then.
#[test]
fn a_released_halo_outlasts_its_main_string() {
    let second = SR as usize / BLOCK_SIZE;
    let p = ModalParams {
        mode: ResonatorMode::Sympathetic,
        damp: 0.5,
        ..Default::default()
    };
    let last_heard = |out: &[f32]| out.iter().rposition(|x| x.abs() > 1e-3).unwrap();
    let full = play_modal(&p, 60, second / 2, 4 * second);
    let bare = play_modal_bare(&p, 60, common::VEL, second / 2, 4 * second);
    let (f, b) = (last_heard(&full), last_heard(&bare));
    assert!(f > b + SR as usize / 20, "halo heard to {f}, main to {b}");
}

/// Ruling: the halo gets no release. After note-off it decays
/// as it does held, within 10 %, over 1 to 2 s. The halo is the full
/// note less the bare one: the
/// halo never drives the main string, and at these levels the tanh is
/// linear.
#[test]
fn a_released_halo_rings_on_its_held_decay() {
    let second = SR as usize / BLOCK_SIZE;
    // DAMP for a 2 s main string, so the halo falls about 15 dB a second.
    let p = ModalParams {
        mode: ResonatorMode::Sympathetic,
        damp: 0.62,
        ..Default::default()
    };
    let halo = |on: usize, off: usize| {
        let full = play_modal(&p, 60, on, off);
        let bare = play_modal_bare(&p, 60, common::VEL, on, off);
        full.iter()
            .zip(&bare)
            .map(|(f, b)| f - b)
            .collect::<Vec<f32>>()
    };
    let held = halo(3 * second, 0);
    let released = halo(second / 2, 5 * second / 2);
    let slope = |x: &[f32]| db_at(x, 2.0) - db_at(x, 1.0);
    let (h, r) = (slope(&held), slope(&released));
    assert!(h < -5.0, "held halo falls {h} dB");
    assert!((r / h - 1.0).abs() < 0.1, "released {r} dB, held {h} dB");
}

/// Bowed's lifted bow at the v1 release's 0.12 s ring: silent within
/// 0.5 s of note-off at C2. At INIT's DAMP it rings about 14 s.
#[test]
fn a_released_bowed_c2_is_silent_within_half_a_second() {
    let second = SR as usize / BLOCK_SIZE;
    let p = ModalParams {
        mode: ResonatorMode::Bowed,
        damp: damp_for(0.12),
        ..Default::default()
    };
    let out = play_modal(&p, 36, second, second);
    assert!(
        common::peak(&out[SR as usize - BLOCK_SIZE..SR as usize]) > 1e-2,
        "bowed"
    );
    let tail = &out[SR as usize * 3 / 2..];
    assert!(common::peak(tail) < 1e-3, "{}", common::peak(tail));
}
