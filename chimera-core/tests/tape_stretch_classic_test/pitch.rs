// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn laws() {
    assert!((d_time_s(0.0) - 0.010).abs() < 1e-8);
    assert!((d_time_s(1.0) - 0.250).abs() < 1e-6);
    assert!((d_time_s(0.5) - 0.050).abs() < 1e-6);
    // Freeze at 0, 1× at ½, 2× at 1; under 1× either way exponential.
    for (m, s) in [
        (-1.0, -1.0),
        (-0.5, -0.2),
        (0.0, 0.0),
        (0.25, 0.2),
        (HALF_SPEED, 0.5),
        (0.5, 1.0),
        (1.0, 2.0),
    ] {
        assert!(
            (time_speed(m) - s).abs() < 1e-4,
            "MOTION {m}: {}",
            time_speed(m)
        );
    }
    // The slow stretches, 0.1× to 0.5×, take 14 detents of MOTION's 1/64.
    let detents = |s: f32| {
        (0..=64)
            .filter(|&k| time_speed(k as f32 / 64.0) < s)
            .count()
    };
    assert!(detents(0.5) - detents(0.1) >= 14);
    // As near `t` as a whole number of periods from the old head allows.
    assert_eq!(lock(1_000.0, 0.0, 100.0), 0.0);
    assert_eq!(lock(1_000.0, 40.0, 100.0), 0.0);
    assert_eq!(lock(1_000.0, 60.0, 100.0), 100.0);
    assert_eq!(lock(10.0, 1_000.0, 100.0), 1_010.0);
    // MONO, pitched, and two periods inside both the window and the D-TIME.
    assert!(locks(StretchType::Mono, 100.0, 200, 200));
    assert!(!locks(StretchType::Mono, 100.5, 200, 1_000));
    assert!(!locks(StretchType::Mono, 100.5, 1_000, 200));
    assert!(!locks(StretchType::Mono, 0.0, 1_000, 1_000));
    assert!(!locks(StretchType::Poly, 100.0, 1_000, 1_000));
}

/// MOTION `HALF_SPEED`, 0.5 and 1 (time at 0.5, 1 and 2): the pitch is the note's
/// within a cent, MONO on a sine, and a click in the source comes out at
/// its time over the speed, within one D-TIME.
#[test]
fn stretch_keeps_pitch() {
    let held = held_plain(&sine(48_000, P, 4 * 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let want = 48_000.0 / P as f64;
    for motion in [HALF_SPEED, 0.5, 1.0] {
        for size in [0.0, 0.5, 1.0] {
            let p = TapeEngineParams {
                motion,
                size,
                ..stretch(StretchType::Mono, P)
            };
            let out = note(&|_| p, &|_| 0.0, &v, 1_100);
            let hz = zero_cross_hz(&out[4_800..]);
            let cents = 1_200.0 * (hz / want).log2();
            assert!(
                cents.abs() < 1.0,
                "MOTION {motion}, SIZE {size}: {cents:.3} cents"
            );
        }
    }

    // A 10 ms burst of 1 kHz, so neither a seam's fade (at 2× the grains
    // tile the source, seam to seam) nor a read between frames can hide
    // it.
    let c = 24_000;
    let mut src = vec![0.0; 2 * 48_000];
    for (k, y) in src[c..c + 480].iter_mut().enumerate() {
        *y = 0.9 * libm::sinf(core::f32::consts::TAU * (k as f32 + 0.5) / 48.0);
    }
    let held = held_plain(&src, 48_000);
    let v = SourceView::strict(&held).unwrap();
    for motion in [HALF_SPEED, 0.5, 1.0] {
        for size in [0.0, 0.5] {
            let p = TapeEngineParams {
                motion,
                size,
                ..stretch(StretchType::Poly, 0.0)
            };
            let out = note(&|_| p, &|_| 0.0, &v, 1_600);
            let at = out.iter().position(|y| y.abs() > 0.05).expect("the click");
            let due = c as f32 / time_speed(motion);
            let d_time = d_time_s(size) * SR as f32;
            assert!(
                (at as f32 - due).abs() <= d_time,
                "MOTION {motion}, SIZE {size}: at {at}, due {due}"
            );
        }
    }
}

/// SIZE 0 → 1 → 0 in 50 ms, in 60 and in 300 blocks, again and again: on
/// a DC source the output holds its value within 1e-6 every sample (the old
/// grain's gain is 1 − the new one's), and each splice comes exactly the
/// length its fade latched after the one before.
#[test]
fn stretch_fades_are_complementary() {
    let held = held_plain(&vec![0.5; 48_000], 48_000);
    let v = SourceView::strict(&held).unwrap();
    for (sweep, motion) in [(38, 0.5), (60, 1.0), (300, -1.0)] {
        let p = |n: usize| {
            let x = (n % sweep) as f32 / sweep as f32;
            TapeEngineParams {
                size: 1.0 - (2.0 * x - 1.0).abs(),
                motion,
                ..stretch(StretchType::Poly, 0.0)
            }
        };
        let mut e = fresh();
        e.note_on(60, &p(0), &v, SR);
        let (out, _, clocks) = run(&mut e, &p, &v, 1_500);
        for (i, y) in out.iter().enumerate().skip(NOTE_ON_RAMP as usize) {
            assert!((y - 0.5).abs() <= 1e-6, "sweep {sweep}: {y} at {i}");
        }
        let s = splices(&clocks);
        assert!(s.len() > 20, "sweep {sweep}: {} splices", s.len());
        for w in s[1..].windows(2) {
            assert_eq!(
                w[1].0 - w[0].0,
                w[0].1 as usize,
                "sweep {sweep}: the splice at {} came before its fade ended",
                w[1].0
            );
        }
    }
}
