// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A sine, MONO, at every D-TIME and at 0.5× and 2× time, the window
/// wrapping: each splice lands in phase, so no step or bend passes the
/// held sine's own, read straight.
#[test]
fn mono_splices_are_click_free() {
    let held = held_plain(&sine(48_000, P, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let (own_step, own_bend) = own(&v);
    for size in [0.0, 0.25, 0.5, 0.75, 1.0] {
        for motion in [HALF_SPEED, 1.0] {
            let p = TapeEngineParams {
                size,
                motion,
                ..stretch(StretchType::Mono, P)
            };
            let out = note(&|_| p, &|_| 0.0, &v, 1_500);
            let (step, bend) = (max_step(&out[B..]), max_bend(&out[B..]));
            assert!(
                step <= 1.02 * own_step && bend <= 1.1 * own_bend,
                "SIZE {size}, MOTION {motion}: step {step} ({own_step}), bend {bend} ({own_bend})"
            );
        }
    }
}

/// POSITION, SIZE and pitch jumping together, fast (60 and 300 blocks to
/// a sweep) and slow, MONO and POLY: no step past the same note's at a
/// fixed setting, at either pitch.
#[test]
fn modulation_is_click_free() {
    let held = held_plain(&sine(48_000, P, 2 * 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    for (kind, period) in [(StretchType::Mono, P), (StretchType::Poly, 0.0)] {
        let base = TapeEngineParams {
            motion: 0.5,
            size: 0.3,
            ..stretch(kind, period)
        };
        let fixed = [0.0, 1_200.0]
            .map(|c| max_step(&note(&|_| base, &|_| c, &v, 3_000)[B..]))
            .into_iter()
            .fold(0.0f32, f32::max);
        for half in [30, 150, 1_500] {
            let up = |n: usize| (n / half) % 2 == 1;
            let p = |n: usize| TapeEngineParams {
                position: if up(n) { 0.8 } else { 0.1 },
                size: if (n / (half / 3 + 1)) % 2 == 1 {
                    1.0
                } else {
                    0.0
                },
                motion: if up(n) { 1.0 } else { -0.6 },
                ..base
            };
            let jumps = max_step(
                &note(
                    &p,
                    &|n| if (n / 7) % 2 == 1 { 1_200.0 } else { 0.0 },
                    &v,
                    3_000,
                )[B..],
            );
            assert!(
                jumps <= 1.25 * fixed,
                "{kind:?}, every {half} blocks: {jumps} against {fixed}"
            );
        }
    }
}

/// White noise, POLY: two grains' fades make no 10 ms RMS stray 3 dB from
/// the render's mean, at any D-TIME or speed (on a source long enough that
/// time never nears its end, where grains start early).
#[test]
fn poly_noise_wobbles_under_3db() {
    let mut rng = XorShift(0x57E7_0004);
    let noise: Vec<f32> = (0..6 * 48_000)
        .map(|_| (rng.next_u32() as f32 / u32::MAX as f32 - 0.5) * 0.8)
        .collect();
    let held = held_plain(&noise, 48_000);
    let v = SourceView::strict(&held).unwrap();
    for size in [0.0, 0.5, 1.0] {
        for motion in [HALF_SPEED, 0.5, 1.0] {
            let p = TapeEngineParams {
                size,
                motion,
                ..stretch(StretchType::Poly, 0.0)
            };
            let out = note(&|_| p, &|_| 0.0, &v, 1_500);
            let win: Vec<f64> = out[4_800..]
                .as_chunks::<480>()
                .0
                .iter()
                .map(|c| c.iter().map(|&y| (y * y) as f64).sum::<f64>() / 480.0)
                .collect();
            let mean = win.iter().sum::<f64>() / win.len() as f64;
            for (k, w) in win.iter().enumerate() {
                let db = 10.0 * (w / mean).log10();
                assert!(
                    db.abs() < 3.0,
                    "SIZE {size}, MOTION {motion}: {db:.2} dB at window {k}"
                );
            }
        }
    }
}

/// The params, MONO and POLY, of `same_as_poly`'s runs.
fn mono_poly(p: TapeEngineParams, v: &SourceView<'_>) -> [(Vec<f32>, Vec<Probe>); 2] {
    [StretchType::Mono, StretchType::Poly].map(|kind| {
        let q = |n: usize| TapeEngineParams {
            kind,
            position: if (n / 50) % 2 == 1 { 0.7 } else { p.position },
            ..p
        };
        let mut e = fresh();
        e.note_on(60, &q(0), v, SR);
        let (out, probes, _) = run(&mut e, &q, v, 800);
        (out, probes)
    })
}

/// PERIOD 0 (an unpitched source): MONO plays exactly as POLY.
#[test]
fn unpitched_mono_is_poly() {
    let held = held_plain(&sine(48_000, P, 24_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    for (size, motion) in [(0.0, 1.0), (0.6, -1.0), (1.0, 0.3)] {
        let p = TapeEngineParams {
            size,
            motion,
            ..stretch(StretchType::Mono, 0.0)
        };
        let [mono, poly] = mono_poly(p, &v);
        assert!(mono.0 == poly.0, "SIZE {size}, MOTION {motion}");
    }
}

/// Review Focus 5: a PERIOD that doesn't fit twice in the window or the
/// D-TIME (W; the D-TIME; just over half either) plays MONO as POLY, bit
/// for bit, every head inside the window; just inside half, MONO locks.
#[test]
fn oversized_period_plays_as_poly() {
    let w = 4_800u32;
    let held = held_plain(&sine(48_000, P, w), 48_000);
    let v = SourceView::strict(&held).unwrap();
    // SIZE 1's D-TIME (12 000 frames) is past W; SIZE 0.5's is 2 400.
    let d = (d_time_s(0.5) * 48_000.0).round();
    for (size, period, plays_poly) in [
        (1.0, w as f32, true),
        (0.5, d, true),
        (1.0, (w / 2 + 1) as f32, true),
        (0.5, d / 2.0 + 1.0, true),
        (1.0, (w - 3) as f32 / 2.0, false),
        (0.5, d / 2.0, false),
    ] {
        let p = TapeEngineParams {
            size,
            motion: 0.7,
            period,
            ..stretch(StretchType::Mono, 0.0)
        };
        let [mono, poly] = mono_poly(p, &v);
        assert_eq!(mono.0 == poly.0, plays_poly, "SIZE {size}, PERIOD {period}");
        for pr in mono.1.iter().chain(&poly.1) {
            let other = pr.other.expect("two grains");
            assert!(pr.head < w && other < w, "PERIOD {period}: {pr:?}");
        }
    }
}
