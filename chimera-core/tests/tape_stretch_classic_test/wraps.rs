// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A window shorter than a grain's travel (SIZE 1's 250 ms on 4 800
/// frames): grains wrap back in it. POLY wraps by the window, which isn't
/// whole periods, so it jumps: what the grain added rides on and fades over
/// `LIFT_S`, so no step passes the sine's own (a corner stays, as under
/// PING-PONG's retargeted clamp). MONO wraps by whole periods: no bend
/// either. Nothing past the window is read.
#[test]
fn grain_wraps_are_click_free() {
    let held = held_plain(&sine(48_000, P, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let own = own(&v);
    // Past the window the source holds full scale: a grain reading there
    // (or a tap) steps.
    let mut src = sine(48_000, P, 4_800);
    src.resize(48_000, 1.0);
    let held = held_plain(&src, 48_000);
    let v = SourceView::strict(&held).unwrap();
    for (kind, period) in [(StretchType::Poly, 0.0), (StretchType::Mono, P)] {
        for motion in [HALF_SPEED, 0.5, 1.0] {
            let p = TapeEngineParams {
                end: 0.1,
                size: 1.0,
                motion,
                ..stretch(kind, period)
            };
            let mut e = fresh();
            e.note_on(60, &p, &v, SR);
            let (out, probes, clocks) = run(&mut e, &|_| p, &v, 1_500);
            let wraps = e.events() as usize - splices(&clocks).len();
            assert!(wraps > 10, "{kind:?}, MOTION {motion}: {wraps} wraps");
            // MONO wraps back by the fewest whole periods that are
            // `WRAP_SAMPLES` of travel (at `inc` 1, 2 periods of 109.3),
            // re-reading its last cycles; POLY by the window.
            let back = (WRAP_SAMPLES as f32 / P).ceil() * P;
            let mut seen = 0;
            for (c, w) in clocks[1..].windows(2).zip(probes[1..].windows(2)) {
                if c[1].pos > c[0].pos && w[1].head < w[0].head {
                    let jump = (w[0].head + B as u32 - w[1].head) as f32;
                    let want = if kind == StretchType::Mono {
                        back
                    } else {
                        4_798.0
                    };
                    assert!(
                        (jump - want).abs() <= 2.0,
                        "{kind:?}: back {jump}, want {want}"
                    );
                    seen += 1;
                }
            }
            assert!(seen > 3, "{kind:?}, MOTION {motion}: {seen} wraps seen");
            let (step, bend) = (max_step(&out[B..]), max_bend(&out[B..]));
            let bent = kind == StretchType::Mono && bend > 1.1 * own.1;
            assert!(
                step <= 1.1 * own.0 && !bent,
                "{kind:?}, MOTION {motion}: {step}, {bend} against {own:?}"
            );
            // Each lift falls away: the DC they leave is a jump's share
            // over the laps (5 ms in 100 ms, at most 2 × 0.05), and the
            // voice's DC blocker takes it.
            let mean = out.iter().sum::<f32>() / out.len() as f32;
            assert!(mean.abs() < 0.1, "{kind:?}, MOTION {motion}: mean {mean}");
            // POLY's hold passes the peak by an eighth at most (private #384);
            // MONO's jump is ~0.
            let peak = out.iter().fold(0f32, |m, y| m.max(y.abs()));
            assert!(peak <= 1.125, "{kind:?}, MOTION {motion}: peak {peak}");
        }
    }
}

/// The shortest window the floor allows at `inc` 16 (4 096 frames) wraps
/// POLY grains under the lift, as any window does: a slow sine there steps
/// no more than its own. (A window under the floor would be a waveform
/// loop, wrapped bare.)
#[test]
fn shortest_window_wraps_under_the_lift() {
    let held = held_plain(&sine(48_000, 2_000.0, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let own = 16.0 * core::f32::consts::TAU / 2_000.0;
    let p = TapeEngineParams {
        start: 0.5,
        end: 0.5,
        size: 0.0,
        motion: 1.0,
        ..stretch(StretchType::Poly, 0.0)
    };
    let mut e = fresh();
    e.set_pitch(4_800.0);
    e.note_on(60, &p, &v, SR);
    let (out, _, clocks) = run(&mut e, &|_| p, &v, 600);
    assert!(
        e.events() as usize > splices(&clocks).len() + 10,
        "it wraps"
    );
    let step = max_step(&out[B..]);
    assert!(step <= 1.25 * own, "{step} against {own}");
}

/// One-shots whose end doesn't meet their start (0.73 of a sine cycle):
/// 100, 400 and 2 000 frames at unity, +24 and +48 st, POLY, time at 1×.
/// Every wrap is lifted, so no step passes the click rule (spec § 9: 4×
/// the source's own at that speed, read straight). Only a true waveform loop (a window under
/// `MIN_PASS_SAMPLES · inc`, wrapping more than once in 16 samples: 100
/// frames at +48 st) wraps bare, as an oscillator's cycle does.
#[test]
fn one_shots_wrap_click_free() {
    let mut worst = Vec::new();
    for frames in [100u32, 400, 2_000] {
        let src = sine(48_000, 1.37 * frames as f32, frames);
        let held = held_plain(&src, 48_000);
        let v = SourceView::strict(&held).unwrap();
        for cents in [0.0f32, 2_400.0, 4_800.0] {
            let inc = libm::exp2f(cents / 1_200.0);
            let w = frames - 2;
            if (w as f32) < 16.0 * inc {
                continue;
            }
            let straight: Vec<f32> = (0..((w - 3) as f32 / inc) as usize)
                .map(|i| v.read(Pos::from_f32(i as f32 * inc)))
                .collect();
            let own = max_step(&straight);
            let p = TapeEngineParams {
                size: 0.5,
                motion: 0.5,
                ..stretch(StretchType::Poly, 0.0)
            };
            let out = note(&|_| p, &|_| cents, &v, 300);
            let peak = out.iter().fold(0f32, |m, y| m.max(y.abs()));
            assert!(peak <= 1.125, "{frames} frames, {cents} cents: peak {peak}");
            let step = max_step(&out[B..]);
            eprintln!("{frames} frames, {cents} cents: {step:.3} against {own:.3}");
            if step > 4.0 * own {
                worst.push(format!(
                    "{frames} frames, {cents} cents: {step} against {own}"
                ));
            }
        }
    }
    assert!(worst.is_empty(), "{worst:#?}");
}

/// The shortest window (START at the source's end: its last 64 frames)
/// plays only what is in it: a sine (13 frames a cycle) there, full scale DC before it, at
/// unity and +48 st, MONO and POLY, every SIZE. The window is 64 frames
/// wide, not the one START leaves: the output swings about 0.
#[test]
fn minimum_window_reads_only_itself() {
    let mut src = vec![1.0; 2_000];
    for (k, y) in src[1_936..].iter_mut().enumerate() {
        *y = 0.5 * libm::sinf(core::f32::consts::TAU * k as f32 / 13.0);
    }
    let held = held_plain(&src, 48_000);
    let v = SourceView::strict(&held).unwrap();
    for (kind, period) in [(StretchType::Mono, 13.0), (StretchType::Poly, 0.0)] {
        for cents in [0.0, 4_800.0] {
            for size in [0.0, 0.5, 1.0] {
                let p = TapeEngineParams {
                    start: 1.0,
                    end: 1.0,
                    size,
                    motion: 1.0,
                    ..stretch(kind, period)
                };
                let out = &note(&|_| p, &|_| cents, &v, 200)[B..];
                let mean = out.iter().sum::<f32>() / out.len() as f32;
                let swings = out
                    .windows(2)
                    .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
                    .count();
                // Lifts lap after lap leave at most an eighth of a jump (up
                // to 1 here) as DC.
                assert!(
                    mean.abs() < 0.125 && swings > 100,
                    "{kind:?}, {cents} cents, SIZE {size}: mean {mean}, {swings} swings"
                );
            }
        }
    }
}

/// POLY on a sine at the shortest D-TIME, the window long: the smoothstep
/// fade leaves no corner where one fade ends and the next starts (a linear
/// one bends the output by twice its slope times the grains' difference).
#[test]
fn splices_have_no_corner() {
    let held = held_plain(&sine(48_000, P, 4 * 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let own = own(&v);
    for motion in [HALF_SPEED, 1.0] {
        let p = TapeEngineParams {
            size: 0.0,
            motion,
            ..stretch(StretchType::Poly, 0.0)
        };
        let out = note(&|_| p, &|_| 0.0, &v, 1_000);
        let bend = max_bend(&out[B..]);
        assert!(
            bend <= 1.5 * own.1,
            "MOTION {motion}: {bend} against {own:?}"
        );
    }
}

/// MONO on a short period at −48 st, then +48 st under the same grains:
/// each wrap was latched at least `INC_MAX` frames, so one subtraction
/// still keeps every head inside the window at the new speed.
#[test]
fn pitch_jump_keeps_wraps_inside() {
    let held = held_plain(&sine(48_000, 4.0, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let p = TapeEngineParams {
        end: 0.1,
        size: 1.0,
        motion: 0.5,
        ..stretch(StretchType::Mono, 4.0)
    };
    let mut e = fresh();
    e.set_pitch(-4_800.0);
    e.note_on(60, &p, &v, SR);
    let mut b = [0.0; B];
    // The jump after the first splices, so grains latched at −48 st play
    // on at +48.
    for n in 0..400 {
        e.set_pitch(if n < 120 { -4_800.0 } else { 4_800.0 });
        e.render(&mut b, &p, &v, SR);
        let pr = e.probe();
        assert!(
            pr.head < 4_800 && pr.other.unwrap() < 4_800,
            "block {n}: {pr:?}"
        );
        assert!(b.iter().all(|y| y.is_finite()));
    }
}

/// A pitch risen mid-grain on the shortest source (64 frames, 2 168 →
/// 4 800 cents for POLY, 2 000 → 4 800 for MONO, after the run-up): each grain is re-judged
/// a waveform loop every block, so lifted wraps stay at most one in
/// `MIN_PASS_SAMPLES` a grain, and those at the new speed go bare.
#[test]
fn pitch_rise_keeps_lifted_wraps_bounded() {
    let held = held_plain(&sine(48_000, 13.0, 64), 48_000);
    let v = SourceView::strict(&held).unwrap();
    // MONO's wrap is 4 periods (52 frames): lifted under 2 040 cents.
    for (kind, period, from) in [
        (StretchType::Poly, 0.0, 2_168.0),
        (StretchType::Mono, 13.0, 2_000.0),
    ] {
        let p = TapeEngineParams {
            size: 1.0,
            motion: 0.5,
            ..stretch(kind, period)
        };
        let mut e = fresh();
        e.set_pitch(from);
        e.note_on(60, &p, &v, SR);
        let mut b = [0.0; B];
        let mut most = 0;
        let mut bare_after = 0;
        for n in 0..200 {
            e.set_pitch(if n < 100 { from } else { 4_800.0 });
            let [lifted, bare] = e.wraps();
            e.render(&mut b, &p, &v, SR);
            let [l2, b2] = e.wraps();
            most = most.max(l2 - lifted);
            if n > 101 {
                bare_after += b2 - bare;
                assert_eq!(l2, lifted, "{kind:?}, block {n}: lifted at inc 16");
            }
            let peak = b.iter().fold(0f32, |m, y| m.max(y.abs()));
            assert!(peak <= 2.0, "{kind:?}, block {n}: peak {peak}");
        }
        let cap = 2 * B as u32 / MIN_PASS_SAMPLES;
        eprintln!(
            "{kind:?}: at most {most} lifted wraps a block, {bare_after} bare after the rise"
        );
        assert!(
            (1..=cap).contains(&most),
            "{kind:?}: {most} lifted wraps a block, at most {cap}"
        );
        assert!(bare_after > 1_000, "{kind:?}: {bare_after} bare wraps");
    }
}
