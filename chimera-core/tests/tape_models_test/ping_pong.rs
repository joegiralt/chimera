// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn ping_pong_turns_are_continuous() {
    let held = held_plain(&sine(48_000, 100.7, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let p = TapeEngineParams {
        machine: TapeMachine::Walk,
        direction: Direction::Ping,
        size: 0.45,
        position: 0.5,
        ..TapeEngineParams::default()
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    let (out, probes) = play(&mut e, &p, &v, 4_000);
    assert!(turns(&probes) >= 100, "{} turns", turns(&probes));
    assert!(probes.iter().all(|pr| pr.other.is_none()));
    let src = sine(48_000, 100.7, 4_800);
    let steady = max_step(&src);
    let worst = max_step(&out[B..]);
    assert!(worst <= 4.0 * steady, "{worst} against {steady}");
    // The head slows to a stop at a turn: no corner in the wave.
    let (steady, worst) = (max_bend(&src), max_bend(&out[B..]));
    assert!(worst <= 2.0 * steady, "bend {worst} against {steady}");
}

/// SIZE 1 → 0.1 on the way up, past the first turn (before it the first
/// pass just follows SIZE): at the top the head is far outside the new
/// loop, so a second head starts inside it and a 5 ms fade moves the output
/// there.
#[test]
fn ping_pong_clamps_with_a_fade() {
    let w = 48_000u32;
    let held = held_plain(&sine(48_000, 100.7, w), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let mut p = TapeEngineParams {
        machine: TapeMachine::Walk,
        direction: Direction::Ping,
        ..TapeEngineParams::default()
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    let (mut out, _) = play(&mut e, &p, &v, 1_550);
    p.size = 0.1;
    let (more, probes) = play(&mut e, &p, &v, 900);
    out.extend_from_slice(&more);
    let ll = loop_len(0.1, w, SourceRate::MAX);
    let j = probes
        .iter()
        .position(|pr| pr.other.is_some())
        .expect("a clamp");
    let fade = (CLAMP_FADE_S * SR as f32).round() as usize;
    assert_eq!(fade, 240);
    // The old head plays on near the turn; the new one is inside the loop.
    assert!(
        probes[j].head > w - 2 * B as u32,
        "old head at {}",
        probes[j].head
    );
    let s = probes[j].gain * fade as f32;
    assert!(
        (s - s.round()).abs() < 1e-3 && (0.0..=B as f32).contains(&s),
        "the fade's first block: {s} samples"
    );
    let s = s.round() as usize;
    for (k, pr) in probes[j..].iter().enumerate() {
        let done = s + k * B;
        if done >= fade {
            assert_eq!(
                pr.other, None,
                "block {k}: the fade outlived {fade} samples"
            );
            break;
        }
        let other = pr.other.expect("the fade runs on");
        assert!(other <= ll + 1, "new head at {other}, loop {ll}");
        assert!(
            (pr.gain - done as f32 / fade as f32).abs() < 1e-5,
            "block {k}"
        );
    }
    let steady = max_step(&sine(48_000, 100.7, 4_800));
    let worst = max_step(&out[B..]);
    assert!(worst <= 4.0 * steady, "{worst} against {steady}");
}

/// POSITION creeping, so each turn latches bounds a fraction of a frame
/// from the last: the head plays on from where it turned, never nudged.
#[test]
fn ping_pong_creeping_bounds_bend_nothing() {
    let held = held_plain(&sine(48_000, 100.7, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let mut p = TapeEngineParams {
        machine: TapeMachine::Walk,
        direction: Direction::Ping,
        size: 0.3,
        position: 0.3,
        ..TapeEngineParams::default()
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    let (mut out, mut probes) = (Vec::new(), Vec::new());
    let mut b = [0.0; BLOCK_SIZE];
    for n in 0..3_000 {
        p.position = 0.3 + n as f32 * 2e-7;
        e.render(&mut b, &p, &v, SR);
        out.extend_from_slice(&b);
        probes.push(e.probe());
    }
    assert!(turns(&probes) >= 50, "{} turns", turns(&probes));
    assert!(probes.iter().all(|pr| pr.other.is_none()));
    let steady = max_bend(&sine(48_000, 100.7, 4_800));
    let bend = max_bend(&out[B..]);
    assert!(bend <= 2.0 * steady, "bend {bend} against {steady}");
}

/// A loop shrunk by 25 to 240 frames under a head going down at POSITION 0
/// (H1): the head is just outside, below frame 0 in the new frame; it
/// clamps under a fade, never wraps.
#[test]
fn ping_pong_small_shrink_at_position_0() {
    let held = held_plain(&sine(48_000, 100.7, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let steady = max_step(&sine(48_000, 100.7, 4_800));
    let w = 48_000u32;
    for shrink in [25u32, 60, 120, 240] {
        let size = 0.8f32;
        let ll = loop_len(size, w, SourceRate::MAX);
        // The SIZE whose loop is `shrink` frames shorter.
        let min = 96.0f32;
        let want = (ll - shrink) as f32;
        let smaller = (want / min).ln() / (w as f32 / min).ln();
        let mut p = TapeEngineParams {
            machine: TapeMachine::Walk,
            direction: Direction::Ping,
            size,
            ..TapeEngineParams::default()
        };
        let mut e = fresh();
        e.note_on(60, &p, &v, SR);
        let (mut out, _) = play(&mut e, &p, &v, 20);
        p.size = smaller;
        for _ in 0..8 {
            let (more, probes) = play(&mut e, &p, &v, ll as usize / B + 2);
            out.extend_from_slice(&more);
            let reach = w + INC_MAX as u32;
            assert!(probes.iter().all(|pr| pr.head <= reach), "shrink {shrink}");
        }
        let worst = max_step(&out[B..]);
        assert!(
            worst <= 4.0 * steady,
            "shrink {shrink}: {worst} against {steady}"
        );
    }
}

/// PING-PONG under a SIZE LFO at several rates and POSITIONs: bounded heads,
/// finite, click-free.
#[test]
fn ping_pong_size_lfo_soak() {
    let held = held_plain(&sine(48_000, 100.7, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let steady = max_step(&sine(48_000, 100.7, 4_800));
    for (rate, position) in [(0.003f32, 0.0f32), (0.02, 0.0), (0.05, 1.0), (0.2, 0.5)] {
        let mut p = TapeEngineParams {
            machine: TapeMachine::Walk,
            direction: Direction::Ping,
            position,
            ..TapeEngineParams::default()
        };
        let mut e = fresh();
        e.note_on(60, &p, &v, SR);
        let mut out = Vec::new();
        let mut b = [0.0; BLOCK_SIZE];
        for n in 0..6_000 {
            p.size = 0.5 + 0.5 * (n as f32 * rate).sin();
            e.render(&mut b, &p, &v, SR);
            out.extend_from_slice(&b);
            assert!(e.probe().head <= 48_000 + INC_MAX as u32);
        }
        assert!(out.iter().all(|y| y.is_finite()));
        let worst = max_step(&out[B..]);
        assert!(worst <= 4.0 * steady, "LFO {rate} at {position}: {worst}");
    }
}

/// The pitch jumping four octaves and back, again and again: a turn sized
/// for the slow head is carried far past the edge by the fast one, and the
/// head that reflects there reads where it never played, so the output
/// fades to it as a clamp's does. Every block is held against the loop's
/// own runs at the two pitches, walked by MOTION and still, at two
/// POSITIONs, and no block passes the sine's peak: a fade retargeted again
/// and again carries the output it left, never more.
#[test]
fn ping_pong_pitch_jumps_are_click_free() {
    let held = held_plain(&sine(48_000, 2_000.0, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    for (motion, position) in [(0.0, 0.3), (0.5, 0.3), (0.0, 0.0)] {
        let p = TapeEngineParams {
            machine: TapeMachine::Walk,
            direction: Direction::Ping,
            size: 0.0,
            position,
            motion,
            ..TapeEngineParams::default()
        };
        let run = |pitch: &dyn Fn(usize) -> f32| {
            let mut e = fresh();
            e.set_pitch(pitch(0));
            e.note_on(60, &p, &v, SR);
            let mut out = Vec::new();
            let mut b = [0.0; BLOCK_SIZE];
            for n in 0..1_200 {
                e.set_pitch(pitch(n));
                e.render(&mut b, &p, &v, SR);
                out.extend_from_slice(&b);
            }
            (max_step(&out[4 * B..]), peak(&out))
        };
        let fixed = run(&|_| 0.0).0.max(run(&|_| 4_800.0).0);
        for half in [7, 13, 29] {
            let (jumps, top) = run(&|n| if (n / half) % 2 == 0 { 4_800.0 } else { 0.0 });
            assert!(
                jumps <= 1.25 * fixed,
                "MOTION {motion}, POSITION {position}, every {half} blocks: {jumps} against {fixed}"
            );
            assert!(
                top <= PEAK_BOUND,
                "MOTION {motion}, POSITION {position}, every {half} blocks: peak {top}"
            );
        }
    }
}

/// PING-PONG under a far POSITION square wave clamps all the time, and a
/// pitch square wave on top makes turns land late and heads land outside
/// while a clamp's fade still runs: those jumps retarget the fade (R1), so
/// the worst step stays within the fixed pitches' own under the same wave.
#[test]
fn ping_pong_jumps_under_a_running_clamp_are_click_free() {
    let held = held_plain(&sine(48_000, 2_000.0, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let mut loud = Vec::new();
    for size in [0.0, 0.2] {
        for motion in [0.0, 0.5] {
            let run = |pitch: &dyn Fn(usize) -> f32| {
                let p = |n: usize| TapeEngineParams {
                    machine: TapeMachine::Walk,
                    direction: Direction::Ping,
                    size,
                    position: if (n / 3).is_multiple_of(2) { 0.1 } else { 0.9 },
                    motion,
                    ..TapeEngineParams::default()
                };
                let mut e = fresh();
                e.set_pitch(pitch(0));
                e.note_on(60, &p(0), &v, SR);
                let mut out = Vec::new();
                let mut b = [0.0; BLOCK_SIZE];
                for n in 0..3_000 {
                    e.set_pitch(pitch(n));
                    e.render(&mut b, &p(n), &v, SR);
                    out.extend_from_slice(&b);
                }
                (max_step(&out[4 * B..]), peak(&out))
            };
            let fixed = run(&|_| 0.0).0.max(run(&|_| 4_800.0).0);
            for half in [2, 3, 7] {
                let (jumps, top) = run(&|n| if (n / half) % 2 == 0 { 4_800.0 } else { 0.0 });
                if jumps > 1.25 * fixed || top > PEAK_BOUND {
                    loud.push(format!(
                        "SIZE {size}, MOTION {motion}, every {half} blocks: {jumps} against {fixed}, peak {top}"
                    ));
                }
            }
        }
    }
    assert!(loud.is_empty(), "{loud:#?}");
}

/// A clamp's fade holds PING-PONG's bounds, but `inc` rising under it still
/// lengthens them to the floor (F2): a 96-frame loop at `inc` 1 clamps under
/// a POSITION jump, then the pitch rises four octaves, and every block's
/// turns stay within the floor's one pass in 16 samples.
#[test]
fn ping_pong_clamp_keeps_the_floor() {
    let held = held_plain(&sine(48_000, 2_000.0, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let mut p = TapeEngineParams {
        machine: TapeMachine::Walk,
        direction: Direction::Ping,
        size: 0.0,
        ..TapeEngineParams::default()
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    let (mut out, _) = play(&mut e, &p, &v, 20);
    p.position = 1.0;
    let mut n = 0;
    while e.probe().other.is_none() {
        out.extend_from_slice(&play(&mut e, &p, &v, 1).0);
        n += 1;
        assert!(n < 100, "no clamp");
    }
    e.set_pitch(4_800.0);
    let most = B as u32 / MIN_PASS_SAMPLES + 1;
    for k in 0..40 {
        let before = e.events();
        out.extend_from_slice(&play(&mut e, &p, &v, 1).0);
        let per = e.events() - before;
        assert!(per <= most, "block {k}: {per} events, at most {most}");
    }
    // Lengthened round the head, the held bounds move nothing.
    let steady = 16.0 * max_step(&sine(48_000, 2_000.0, 4_800));
    let worst = max_step(&out[B..]);
    assert!(worst <= 2.0 * steady, "{worst} against {steady}");
}
