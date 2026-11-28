// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// MOTION 0: the time pointer stands still for 2 s while the grains play.
#[test]
fn freeze_holds_time() {
    let held = held_plain(&sine(48_000, P, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    for position in [0.0, 0.3] {
        let p = TapeEngineParams {
            position,
            size: 0.4,
            ..stretch(StretchType::Mono, P)
        };
        let mut e = fresh();
        e.note_on(60, &p, &v, SR);
        let (out, _, clocks) = run(&mut e, &|_| p, &v, 1_500);
        let t = clocks[0].t;
        assert!(clocks.iter().all(|c| c.t == t), "POSITION {position}");
        // POSITION of the window, its first frame and last two left out.
        assert_eq!(t.whole(), (1.0 + position * 47_997.0) as u32);
        assert!(splices(&clocks).len() > 50);
        assert!(out[B..].iter().any(|y| y.abs() > 0.5), "it sounds");
    }
}

/// MOTION −1: time runs backward, one frame a sample, while every grain's
/// head runs forward.
#[test]
fn reverse_time_plays_grains_forward() {
    let held = held_plain(&sine(48_000, P, 2 * 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let p = TapeEngineParams {
        position: 0.8,
        motion: -1.0,
        size: 0.5,
        ..stretch(StretchType::Poly, 0.0)
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    let (_, probes, clocks) = run(&mut e, &|_| p, &v, 1_000);
    for (k, c) in clocks.windows(2).enumerate() {
        let fell = c[0].t.whole() as i64 - c[1].t.whole() as i64;
        assert!((63..=65).contains(&fell), "block {k}: T moved {fell}");
    }
    let mut runs = 0;
    for (k, w) in probes.windows(2).enumerate() {
        // Between splices each grain plays on forward.
        if clocks[k + 1].pos > clocks[k].pos {
            runs += 1;
            assert!(w[1].head > w[0].head, "block {k}: {w:?}");
            assert!(w[1].other > w[0].other, "block {k}: {w:?}");
        }
    }
    assert!(runs > 800);
}

/// The first grain is pending: SIZE taken at note-on (1, 250 ms) and then
/// dropped to 0 (10 ms) splices within the eased D-TIME, not after the
/// 125 ms the note-on latched.
#[test]
fn run_up_follows_the_block() {
    let held = held_plain(&sine(48_000, P, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let p = |n: usize| TapeEngineParams {
        size: if n == 0 { 1.0 } else { 0.0 },
        motion: 0.5,
        ..stretch(StretchType::Poly, 0.0)
    };
    let mut e = fresh();
    e.note_on(60, &p(0), &v, SR);
    let (_, _, clocks) = run(&mut e, &p, &v, 40);
    let first = splices(&clocks)[0].0;
    assert!(first < 20 * B, "first splice at {first}");
}

/// Time wraps in a window of 4 800 frames again and again, MONO and POLY,
/// at 0.5×, 1× and 2×. The splice's fade carries the output from the
/// window's end to its start, and grains that reach the end wrap under the
/// lift. No step passes the sine's own, and MONO, whose splices land in
/// phase and whose grains wrap by whole periods, no bend either. (POLY's
/// linear fades bend the output by up to twice their slope where one ends
/// and the next starts: the S950's splice, by design.)
#[test]
fn time_wraps_under_the_fade() {
    let held = held_plain(&sine(48_000, P, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let own = own(&v);
    for (kind, period) in [(StretchType::Mono, P), (StretchType::Poly, 0.0)] {
        for motion in [HALF_SPEED, 0.5, 1.0] {
            let p = TapeEngineParams {
                end: 0.1,
                size: 0.3,
                motion,
                ..stretch(kind, period)
            };
            let mut e = fresh();
            e.note_on(60, &p, &v, SR);
            let (out, _, clocks) = run(&mut e, &|_| p, &v, 1_500);
            let laps = clocks.windows(2).filter(|c| c[1].t < c[0].t).count();
            assert!(laps >= 5, "{kind:?}, MOTION {motion}: {laps} laps");
            let peak = out.iter().fold(0f32, |m, y| m.max(y.abs()));
            assert!(peak <= 2.0, "{kind:?}, MOTION {motion}: peak {peak}");
            let (step, bend) = (max_step(&out[B..]), max_bend(&out[B..]));
            let bent = kind == StretchType::Mono && bend > 1.1 * own.1;
            assert!(
                step <= 1.1 * own.0 && !bent,
                "{kind:?}, MOTION {motion}: step {step}, bend {bend} against {own:?}"
            );
        }
    }
}
