// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn scrub_finger_is_bounded() {
    let w = 4 * 48_000u32;
    let held = held_plain(&sine(48_000, 100.7, w), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let most = INC_MAX as i64 * B as i64;
    let ll = loop_len(0.0, w, SourceRate::MAX) as i64;
    for (motion, from, to) in [(0.0, 0.0, 1.0), (0.0, 1.0, 0.0), (0.5, 0.0, 1.0)] {
        let mut p = TapeEngineParams {
            machine: TapeMachine::Scrub,
            size: 0.0,
            drag: 0.0,
            motion,
            position: from,
            ..TapeEngineParams::default()
        };
        let mut e = fresh();
        e.note_on(60, &p, &v, SR);
        let (_, a) = play(&mut e, &p, &v, 4);
        p.position = to;
        let (_, b) = play(&mut e, &p, &v, 200);
        let probes: Vec<_> = a[a.len() - 1..].iter().chain(&b).copied().collect();
        let d = moves(&probes);
        // Within a block the speed is constant: a block's move bounds it.
        for (k, &m) in d.iter().enumerate() {
            assert!(
                m.abs() <= most + 1 || (m < 0 && motion > 0.0 && -m <= most + ll),
                "MOTION {motion}, {from} → {to}: block {k} moved {m}"
            );
        }
        let at_bound = d.iter().filter(|m| m.abs() >= most - 1).count();
        assert!(
            at_bound >= 20,
            "MOTION {motion}: {at_bound} blocks at the bound"
        );
    }
}

#[test]
fn scrub_drag_slews() {
    let w = 9_600u32;
    let held = held_plain(&sine(48_000, 100.7, w), 48_000);
    let v = SourceView::strict(&held).unwrap();
    for drag in [0.3, 0.5, 1.0] {
        let mut p = TapeEngineParams {
            machine: TapeMachine::Scrub,
            size: 0.0,
            drag,
            ..TapeEngineParams::default()
        };
        let mut e = fresh();
        e.note_on(60, &p, &v, SR);
        let (_, a) = play(&mut e, &p, &v, 2);
        let h0 = a[1].head as f32;
        p.position = 1.0;
        let (_, b) = play(&mut e, &p, &v, 600);
        let span = (w - loop_len(0.0, w, SourceRate::MAX)) as f32;
        let n = 1 + b
            .iter()
            .position(|pr| pr.head as f32 - h0 >= 0.632 * span)
            .expect("the finger arrives");
        // Three one-poles in series, the aim's two (`AIM_S` each, ADR
        // 0205) then DRAG's: the time their step response reaches 63 %,
        // in continuous time.
        let k = |tau: f32| 1.0 / (tau * SR as f32);
        let (ka, kf) = (k(AIM_S), k(drag_s(drag)));
        let (mut a1, mut a2, mut f) = (0.0f32, 0.0f32, 0.0f32);
        let want = (0..48_000)
            .find(|_| {
                a1 += ka * (1.0 - a1);
                a2 += ka * (a1 - a2);
                f += kf * (a2 - f);
                f >= 0.632
            })
            .unwrap() as f32;
        let got = (n * B) as f32;
        assert!(
            (got - want).abs() <= 2.0 * B as f32,
            "DRAG {drag}: 63 % at {got} samples, want {want}"
        );
    }
}

/// POSITION's steps never step the finger's speed (ADR 0200): a jump
/// starts the reel moving over blocks, not at once, and a staircase at a
/// UI pass's rate (a detent every 33 ms, the jog's) moves the head at an
/// even speed, not a sawtooth of it, at every DRAG.
#[test]
fn scrub_finger_speed_never_steps() {
    let w = 4 * 48_000u32;
    let held = held_plain(&sine(48_000, 100.7, w), 48_000);
    let v = SourceView::strict(&held).unwrap();
    for drag in [0.0, 0.3, 0.6, 1.0] {
        let base = TapeEngineParams {
            machine: TapeMachine::Scrub,
            size: 0.0,
            drag,
            motion: 0.0,
            ..TapeEngineParams::default()
        };
        // A jump 0 → 0.5: no block's speed is more than a quarter of the
        // peak's from the last block's.
        let mut p = base;
        let mut e = fresh();
        e.note_on(60, &p, &v, SR);
        let (_, a) = play(&mut e, &p, &v, 4);
        p.position = 0.5;
        let (_, b) = play(&mut e, &p, &v, 200);
        let probes: Vec<_> = a[a.len() - 1..].iter().chain(&b).copied().collect();
        let d = moves(&probes);
        let top = d.iter().fold(0i64, |m, x| m.max(x.abs())) as f32;
        let step = d.windows(2).fold(0i64, |m, x| m.max((x[1] - x[0]).abs())) as f32;
        // The aim's two poles (ADR 0205): measured 0.15 of the peak at
        // most, at DRAG 0 (0.4 with one).
        assert!(
            d[0].abs() as f32 <= 0.2 * top && step <= 0.2 * top,
            "drag {drag}, a jump: first block {} and largest change {step} of a peak {top}",
            d[0]
        );
        // A staircase: 1/256 of the window every 25 blocks (33.3 ms), 2.5 s.
        let mut p = base;
        let mut e = fresh();
        e.note_on(60, &p, &v, SR);
        let mut probes = Vec::new();
        for k in 0..1_875 {
            if k % 25 == 0 {
                p.position += 1.0 / 256.0;
            }
            let (_, pr) = play(&mut e, &p, &v, 1);
            probes.extend(pr);
        }
        // The second half, the reel up to speed: two blocks a reading, so a
        // frame's rounding is under 2 %.
        let d: Vec<i64> = moves(&probes[940..])
            .chunks(2)
            .map(|c| c.iter().sum())
            .collect();
        let (lo, hi) = d
            .iter()
            .fold((i64::MAX, 0), |(l, h), &x| (l.min(x), h.max(x)));
        // ×1.16 at most, at DRAG 0 (ADR 0205; 1.4 with one aim pole).
        assert!(
            hi as f32 <= 1.2 * lo as f32,
            "drag {drag}, a staircase: the finger's speed swings {lo}..{hi} frames a reading"
        );
    }
}
