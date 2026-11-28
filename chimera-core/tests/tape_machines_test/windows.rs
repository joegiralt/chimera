// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Task 6's `reverse_is_loop_mirrored`, ported: LOOP with END before START
/// is LOOP on the reversed source, the window mirrored.
#[test]
fn order_reverses_loop() {
    let x = saw_with_burst(48_000, 0.5);
    let rev: Vec<f32> = x.iter().rev().copied().collect();
    let (held, held_rev) = (held_plain(&x, 48_000), held_plain(&rev, 48_000));
    let (v, v_rev) = (
        SourceView::strict(&held).unwrap(),
        SourceView::strict(&held_rev).unwrap(),
    );
    for (start, end, position, size, xfade, motion) in [
        (1.0, 0.0, 0.0, 1.0, 0.1, 0.0),
        (0.8, 0.2, 0.3, 0.6, 0.2, 0.0),
        (0.9, 0.1, 0.7, 0.4, 0.5, 0.3),
    ] {
        let p = P {
            start,
            end,
            position,
            size,
            xfade,
            motion,
            ..P::default()
        };
        let q = P {
            start: 1.0 - start,
            end: 1.0 - end,
            ..p
        };
        let (mut a, mut b) = (fresh(), fresh());
        a.note_on(57, &p, &v, SR);
        b.note_on(57, &q, &v_rev, SR);
        let (ya, _) = play(&mut a, &p, &v, 800);
        let (yb, _) = play(&mut b, &q, &v_rev, 800);
        for (i, (s, t)) in ya.iter().zip(&yb).enumerate().skip(NOTE_ON_RAMP as usize) {
            assert!(
                (s - t).abs() < 1e-6,
                "{start}..{end}: sample {i}: {s} against {t}"
            );
        }
        assert_eq!(a.dirs(), [Dir::Rev; 2]);
    }
}

#[test]
fn min_window_both_sides() {
    let e = 1e-5;
    assert_eq!(
        Window::of(0.5, 0.5 + e, 10_000, 96),
        Window {
            lo: 5_000,
            hi: 5_096,
            dir: Dir::Fwd
        }
    );
    assert_eq!(
        Window::of(0.5, 0.5 - e, 10_000, 96),
        Window {
            lo: 4_904,
            hi: 5_000,
            dir: Dir::Rev
        }
    );
    assert_eq!(Window::of(0.5, 0.5, 10_000, 96).dir, Dir::Fwd);
    assert_eq!(Window::of(0.5, 0.5, 10_000, 96).lo, 5_000);
    // At the source's edges the head still starts at START: the window
    // shortens there rather than reach past it (12b review F1).
    assert_eq!(
        Window::of(0.001, 0.0, 10_000, 96),
        Window {
            lo: 0,
            hi: 10,
            dir: Dir::Rev
        }
    );
    assert_eq!(
        Window::of(0.0001, 0.0, 10_000, 96),
        Window {
            lo: 0,
            hi: 1,
            dir: Dir::Rev
        }
    );
    assert_eq!(Window::of(1e-6, 0.0, 10_000, 96).frames(), 1, "never empty");
    assert_eq!(
        Window::of(0.999, 1.0, 10_000, 96),
        Window {
            lo: 9_990,
            hi: 10_000,
            dir: Dir::Fwd
        }
    );
    assert_eq!(Window::of(1.0, 1.0, 10_000, 96).frames(), 1, "never empty");
    // Wide enough, it is the sorted pair.
    assert_eq!(
        Window::of(0.8, 0.2, 10_000, 96),
        Window {
            lo: 2_000,
            hi: 8_000,
            dir: Dir::Rev
        }
    );
}

#[test]
fn flip_lands_at_a_wrap() {
    let held = sine_src(48_000);
    let v = SourceView::strict(&held).unwrap();
    let p = P {
        start: 0.5,
        end: 0.9,
        ..P::default()
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    play(&mut e, &p, &v, 40);
    // END stepped across START mid-pass.
    let q = P { end: 0.1, ..p };
    let mut last = e.probe().head;
    let (mut before, mut during, mut after, mut falls) = (0, 0, 0, 0);
    for _ in 0..1_000 {
        let (_, pr) = play(&mut e, &q, &v, 1);
        let pr = pr[0];
        match e.dirs() {
            [Dir::Fwd, Dir::Fwd] => {
                assert_eq!(during + after, 0, "no flip back");
                assert!(pr.head > last, "forward until the wrap");
                before += 1;
            }
            [Dir::Fwd, Dir::Rev] => {
                assert!(pr.other.is_some(), "the flip fades");
                assert!(pr.head > last, "the old head runs on the old way");
                during += 1;
            }
            [Dir::Rev, Dir::Rev] => {
                assert!(during > 0, "only through a fade");
                // Down, but for its own wraps back up.
                if pr.head < last {
                    falls += 1;
                }
                after += 1;
            }
            d => panic!("{d:?}"),
        }
        last = pr.head;
    }
    assert!(before > 50, "{before} blocks before the wrap");
    assert!(during > 10 && after > 100, "{during} fading, {after} after");
    assert!(
        falls * 10 >= after * 9,
        "{falls} of {after} blocks reversed"
    );
}

/// A sine; END swept 1 → 0 → 1 across START 0.5 over 2 s, every block.
fn sweep_end(xfade: f32) -> (Vec<f32>, Vec<[Dir; 2]>) {
    let held = sine_src(48_000);
    let v = SourceView::strict(&held).unwrap();
    let p = P {
        start: 0.5,
        xfade,
        ..P::default()
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    let blocks = 2 * SR as usize / B;
    let (mut out, mut dirs) = (Vec::new(), Vec::new());
    let mut b = [0.0; B];
    for n in 0..blocks {
        let t = n as f32 / blocks as f32;
        let q = P {
            end: (2.0 * t - 1.0).abs(),
            ..p
        };
        e.render(&mut b, &q, &v, SR);
        out.extend_from_slice(&b);
        dirs.push(e.dirs());
    }
    (out, dirs)
}

#[test]
fn direction_flips_are_click_free() {
    let steady = max_step(&sine(48_000, 100.7, 4_800));
    for xfade in [0.1, 0.5] {
        let (out, dirs) = sweep_end(xfade);
        let flips = dirs.iter().filter(|d| d[0] != d[1]).count();
        assert!(flips > 0, "XFADE {xfade}: no flip");
        let worst = max_step(&out[B..]);
        assert!(
            worst <= 4.0 * steady,
            "XFADE {xfade}: {worst} against {steady}"
        );
    }
    // XFADE 0 splices hard by request, but a flip takes the clamp's 5 ms
    // fade: about 240 samples a flip.
    let (_, dirs) = sweep_end(0.0);
    let len = (CLAMP_FADE_S * SR as f32) as usize;
    let mut runs = Vec::new();
    let mut n = 0;
    for d in &dirs {
        if d[0] != d[1] {
            n += 1;
        } else if n > 0 {
            runs.push(n);
            n = 0;
        }
    }
    assert!(!runs.is_empty());
    for n in runs {
        // 240 samples span 4 or 5 blocks' ends.
        assert!(
            (len / B..=len / B + 1).contains(&n),
            "a flip faded over {n} blocks"
        );
    }
    // A flip at XFADE 0 with no hard splice near it (the loop is the
    // window, its first pass running): no click across it.
    let held = sine_src(48_000);
    let v = SourceView::strict(&held).unwrap();
    let p = P {
        start: 0.5,
        end: 0.9,
        xfade: 0.0,
        ..P::default()
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    let (mut out, _) = play(&mut e, &p, &v, 40);
    let q = P { end: 0.1, ..p };
    let mut span = None;
    for n in 40..600 {
        out.extend(play(&mut e, &q, &v, 1).0);
        if e.dirs()[0] != e.dirs()[1] && span.is_none() {
            span = Some(n);
        }
    }
    let at = span.expect("a flip");
    let worst = max_step(&out[(at - 2) * B..(at + 8) * B]);
    assert!(worst <= 4.0 * steady, "flip: {worst} against {steady}");
}

#[test]
fn stretch_flip_lands_at_a_splice() {
    let held = sine_src(96_000);
    let v = SourceView::strict(&held).unwrap();
    let p = P {
        machine: TapeMachine::Stretch,
        start: 0.5,
        end: 0.9,
        motion: 0.5,
        period: 100.7,
        size: 0.3,
        ..P::default()
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    let (mut out, _) = play(&mut e, &p, &v, 30);
    let q = P { end: 0.1, ..p };
    let mut prev = e.dirs();
    let mut starts = Vec::new();
    let (mut last, mut down, mut both) = (e.probe(), 0, 0);
    for _ in 0..600 {
        let pos_before = e.grain().pos;
        let (y, pr) = play(&mut e, &q, &v, 1);
        // Both grains reversed and no splice between: both read down.
        if prev == [Dir::Rev; 2] && e.dirs() == [Dir::Rev; 2] && e.grain().pos > pos_before {
            both += 1;
            if pr[0].head < last.head && pr[0].other < last.other {
                down += 1;
            }
        }
        last = pr[0];
        out.extend_from_slice(&y);
        let d = e.dirs();
        let spliced = e.grain().pos < pos_before;
        if d != prev {
            assert!(
                spliced,
                "the grains turned only at a splice: {prev:?} → {d:?}"
            );
        }
        if spliced && d == [Dir::Rev; 2] {
            starts.push(pr[0].other.unwrap());
        }
        let g = pr[0].gain;
        assert!((0.0..=1.0).contains(&g));
        assert!((g + (1.0 - g) - 1.0).abs() < 1e-6);
        prev = d;
    }
    assert_eq!(prev, [Dir::Rev; 2]);
    assert!(
        both > 50 && down * 10 >= both * 9,
        "{down} of {both} blocks read down"
    );
    // Reversed, time walks from START (frame 48 000) down.
    assert!(starts.len() > 10, "{} reversed splices", starts.len());
    let falls = starts.windows(2).filter(|w| w[1] < w[0]).count();
    assert!(falls * 10 >= starts.len() * 8, "{starts:?}");
    assert!(starts[0] <= 48_000 && starts[0] > 40_000, "{}", starts[0]);
    let steady = max_step(&sine(48_000, 100.7, 4_800));
    let worst = max_step(&out[B..]);
    assert!(worst <= 4.0 * steady, "{worst} against {steady}");
}

/// Reversed, STRETCH's two grains move down as one, at the note's speed
/// as it ramps (a pitch moving every block): neither runs off on its own.
#[test]
fn stretch_reversed_grains_move_as_one() {
    let held = sine_src(96_000);
    let v = SourceView::strict(&held).unwrap();
    let p = P {
        machine: TapeMachine::Stretch,
        start: 0.9,
        end: 0.1,
        motion: 0.5,
        size: 1.0,
        ..P::default()
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    assert_eq!(e.dirs(), [Dir::Rev; 2]);
    let mut last = e.probe();
    let mut checked = 0;
    for n in 0..400 {
        e.set_pitch(if n % 2 == 0 { 600.0 } else { -600.0 });
        let pos_before = e.grain().pos;
        let (_, pr) = play(&mut e, &p, &v, 1);
        let pr = pr[0];
        let d0 = last.head as i64 - pr.head as i64;
        let d1 = last.other.unwrap() as i64 - pr.other.unwrap() as i64;
        // No splice, no wrap: both read down by the same travel.
        if e.grain().pos > pos_before && (1..200).contains(&d0) && (1..200).contains(&d1) {
            assert!((d0 - d1).abs() <= 1, "block {n}: {d0} against {d1}");
            checked += 1;
        }
        last = pr;
    }
    assert!(checked > 100, "{checked} blocks");
}

#[test]
fn sorted_window_models_ignore_order() {
    let held = sine_src(48_000);
    let wave = held_transwave(512, 4, |f, h| if h == 1 + f as u32 { 0.5 } else { 0.0 });
    for (model, mode, motion) in [
        (TapeModel::Walk, Direction::Ping, 0.2),
        (TapeModel::Scrub, Direction::Loop, 0.5),
        (TapeModel::Transwave, Direction::Loop, 0.3),
    ] {
        let src = if model == TapeModel::Transwave {
            &wave
        } else {
            &held
        };
        let v = SourceView::strict(src).unwrap();
        let p = P {
            machine: TapeMachine::of(model),
            direction: mode,
            start: 0.2,
            end: 0.8,
            motion,
            size: 0.5,
            position: 0.3,
            ..P::default()
        };
        let q = P {
            start: 0.8,
            end: 0.2,
            ..p
        };
        let (mut a, mut b) = (fresh(), fresh());
        a.note_on(60, &p, &v, SR);
        b.note_on(60, &q, &v, SR);
        let (ya, _) = play(&mut a, &p, &v, 400);
        let (yb, _) = play(&mut b, &q, &v, 400);
        for (i, (s, t)) in ya.iter().zip(&yb).enumerate() {
            assert_eq!(s.to_bits(), t.to_bits(), "{model:?}: sample {i}");
        }
    }
}
