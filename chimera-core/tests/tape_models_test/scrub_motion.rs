// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A stopped tape is silent (spec § 2 SCRUB): MOTION 0 and a still finger
/// hold no value, from the note-on; once the tape moves the output eases
/// back in, and when it stops again it eases out, each without a step.
#[test]
fn scrub_still_is_silent() {
    let held = held_plain(&sine(48_000, 100.7, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let mut p = TapeEngineParams {
        machine: TapeMachine::Scrub,
        position: 0.3,
        size: 0.2,
        ..TapeEngineParams::default()
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    let (out, _) = play(&mut e, &p, &v, 50);
    assert!(out.iter().all(|&y| y == 0.0), "a still tape sounds");
    p.motion = 0.5;
    let (moving, _) = play(&mut e, &p, &v, 50);
    assert!(moving[moving.len() - B..].iter().any(|y| y.abs() > 0.5));
    p.motion = 0.0;
    let (stopping, _) = play(&mut e, &p, &v, 400);
    let tail = &stopping[stopping.len() - B..];
    assert!(
        tail.iter().all(|&y| y == 0.0),
        "the tape stopped, still sounding"
    );
    let all: Vec<f32> = [moving, stopping].concat();
    let steady = max_step(&sine(48_000, 100.7, 4_800));
    assert!(max_step(&all) <= 4.0 * steady);
}

/// The tape just under `STILL` (the finger creeping at 0.8 of it) stays
/// stopped and silent from its note-on, never toggling; at 1.5× it stays
/// stopped from a stop and moving from a start (hysteresis). The heads play
/// on underneath either way (N1): a hushed block is still read.
#[test]
fn scrub_stop_has_hysteresis() {
    let w = 48_000u32;
    let held = held_plain(&sine(48_000, 100.7, w), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let span = (w - loop_len(0.2, w, SourceRate::MAX)) as f32;
    // (speed, its first 100 blocks', silent after): a stopped tape starts
    // only over 2×, a moving one stops only under 1×.
    for (speed, start, silent) in [
        (0.8e-3f32, 0.8e-3f32, true),
        (1.5e-3, 1.5e-3, true),
        (1.5e-3, 4e-3, false),
    ] {
        let mut p = TapeEngineParams {
            machine: TapeMachine::Scrub,
            size: 0.2,
            drag: 0.0,
            ..TapeEngineParams::default()
        };
        let mut e = fresh();
        e.note_on(60, &p, &v, SR);
        let mut pos = 0.0f32;
        let mut b = [0.0; BLOCK_SIZE];
        let (mut first_head, mut last_head) = (0, 0);
        for n in 0..3_000 {
            let sp = if n < 100 { start } else { speed };
            pos += sp * B as f32 / span;
            p.position = pos;
            e.render(&mut b, &p, &v, SR);
            if n == 200 {
                first_head = e.probe().head;
            }
            last_head = e.probe().head;
            if n >= 200 {
                if silent {
                    assert!(b.iter().all(|&y| y == 0.0), "{speed}: block {n} sounds");
                } else {
                    assert!(b.iter().any(|&y| y != 0.0), "{speed}: block {n} is silent");
                }
            }
        }
        // The finger moved on underneath: 2 800 blocks at `speed`.
        let moved = (last_head - first_head) as f32;
        let want = speed * 2_799.0 * B as f32;
        assert!(
            (moved / want - 1.0).abs() < 0.05,
            "{speed}: moved {moved}, want {want}"
        );
    }
}

/// A mid-note stop through the voice's DC blocker: the held value leaves
/// over `HUSH_S` without a step above the material's own (a slow sine, so
/// a 1 ms hush's tick would show).
#[test]
fn scrub_mid_note_stop_passes_the_dc_blocker() {
    use chimera_core::dsp::dc_blocker::DcBlocker;
    use chimera_core::dsp::voice::DC_HZ;
    let held = held_plain(&sine(48_000, 2_000.0, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    for stop_at in [50usize, 57, 63, 71] {
        let mut p = TapeEngineParams {
            machine: TapeMachine::Scrub,
            size: 0.5,
            position: 0.3,
            motion: 0.5,
            ..TapeEngineParams::default()
        };
        let mut e = fresh();
        e.note_on(60, &p, &v, SR);
        let mut dc = DcBlocker::new(DC_HZ, SR);
        let mut out = Vec::new();
        let mut b = [0.0; BLOCK_SIZE];
        for n in 0..stop_at + 400 {
            if n == stop_at {
                p.motion = 0.0;
            }
            if n == stop_at + 200 {
                p.motion = 0.5;
            }
            e.render(&mut b, &p, &v, SR);
            out.extend(b.iter().map(|&x| dc.process(x)));
        }
        let own = max_step(&out[20 * B..stop_at * B]);
        let worst = max_step(&out[stop_at * B..]);
        assert!(
            worst <= own * 1.05,
            "stop at block {stop_at}: {worst} against {own}"
        );
    }
}

/// MOTION 0.5 plays the loop at the note's speed (`inc` 1 here); POSITION
/// ramped 0 → 1 over a second drags the head a further `W − Ll` frames a
/// second.
#[test]
fn scrub_moving_finger_bends_pitch() {
    let w = 4 * 48_000u32;
    let held = held_plain(&sine(48_000, 100.7, w), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let mut p = TapeEngineParams {
        machine: TapeMachine::Scrub,
        size: 0.5,
        motion: 0.5,
        drag: 0.0,
        ..TapeEngineParams::default()
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    let blocks = SR as usize / B;
    let mut probes = Vec::new();
    let mut b = [0.0; BLOCK_SIZE];
    for n in 0..blocks {
        p.position = (n * B) as f32 / SR as f32;
        e.render(&mut b, &p, &v, SR);
        probes.push(e.probe());
    }
    let ll = loop_len(0.5, w, SourceRate::MAX);
    let want = (1.0 + (w - ll) as f64 / SR as f64) * B as f64;
    let mut d = moves(&probes[blocks / 4..3 * blocks / 4]);
    d.sort();
    let median = d[d.len() / 2] as f64;
    assert!(
        (median / want - 1.0).abs() < 0.01,
        "{median} frames a block, want {want}"
    );
}

/// MOTION swept through 0 again and again, with a long fade half the time:
/// the loop turns round in and out of fades, and never clicks.
#[test]
fn scrub_turns_are_click_free() {
    let held = held_plain(&sine(48_000, 100.7, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let steady = max_step(&sine(48_000, 100.7, 4_800));
    for (size, xfade) in [(0.3, 0.5), (0.5, 0.2)] {
        let mut p = TapeEngineParams {
            machine: TapeMachine::Scrub,
            size,
            xfade,
            position: 0.4,
            ..TapeEngineParams::default()
        };
        let mut e = fresh();
        e.note_on(60, &p, &v, SR);
        let (mut out, mut flips, mut was) = (Vec::new(), 0, 0.0f32);
        let mut b = [0.0; BLOCK_SIZE];
        for n in 0..6_000 {
            p.motion = (n as f32 * 0.037).sin();
            if p.motion.signum() != was.signum() {
                flips += 1;
            }
            was = p.motion;
            e.render(&mut b, &p, &v, SR);
            out.extend_from_slice(&b);
        }
        assert!(flips >= 50, "{flips} turns");
        assert!(out.iter().all(|y| y.is_finite()));
        // At twice the source's speed, the sine's own bend is 4 times.
        let bend = max_bend(&out[B..]);
        let steady_bend = 4.0 * max_bend(&sine(48_000, 100.7, 4_800));
        assert!(
            bend <= 2.0 * steady_bend,
            "SIZE {size} XFADE {xfade}: bend {bend} against {steady_bend}"
        );
        let worst = max_step(&out[B..]);
        assert!(
            worst <= 4.0 * steady,
            "SIZE {size} XFADE {xfade}: {worst} against {steady}"
        );
    }
}

/// MOTION below 0 plays the loop backward, at its own speed: from the
/// note-on, and after turning round from forward.
#[test]
fn scrub_motion_below_zero_plays_backward() {
    let w = 48_000u32;
    let held = held_plain(&sine(48_000, 100.7, w), 48_000);
    let v = SourceView::strict(&held).unwrap();
    for (from, to) in [(-0.5, -0.5), (0.5, -0.5), (-0.25, 1.0)] {
        let mut p = TapeEngineParams {
            machine: TapeMachine::Scrub,
            size: 0.8,
            position: 0.5,
            motion: from,
            ..TapeEngineParams::default()
        };
        let mut e = fresh();
        e.note_on(60, &p, &v, SR);
        play(&mut e, &p, &v, 50);
        p.motion = to;
        let (_, probes) = play(&mut e, &p, &v, 400);
        let mut d = moves(&probes[100..]);
        d.sort();
        let median = d[d.len() / 2] as f32;
        let want = 2.0 * to * B as f32;
        assert!(
            (median - want).abs() <= 1.0,
            "MOTION {from} → {to}: {median} frames a block, want {want}"
        );
    }
}

/// MOTION crawling about 0, so the loop's fades and its turns come at a
/// crawl, where any corner stands out: no bend past the sine's own at the
/// fastest crawl, ten times over.
#[test]
fn scrub_crawl_has_no_corner() {
    let held = held_plain(&sine(48_000, 100.7, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let mut p = TapeEngineParams {
        machine: TapeMachine::Scrub,
        size: 0.0,
        xfade: 0.5,
        position: 0.3,
        ..TapeEngineParams::default()
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    let (mut out, mut flips, mut was) = (Vec::new(), 0, 0.0f32);
    let mut b = [0.0; BLOCK_SIZE];
    for n in 0..20_000 {
        p.motion = 0.02 * (n as f32 * 0.004).sin();
        // The finger creeps (2e-3 frames a sample), so the tape never
        // counts as stopped: its silence is `scrub_still_is_silent`'s.
        p.position = 0.3 + n as f32 * 2.7e-6;
        if p.motion.signum() != was.signum() {
            flips += 1;
        }
        was = p.motion;
        e.render(&mut b, &p, &v, SR);
        out.extend_from_slice(&b);
    }
    assert!(flips >= 10, "{flips} turns");
    let fastest = 0.042f32;
    let steady = fastest * fastest * max_bend(&sine(48_000, 100.7, 4_800));
    // From block 200: the note starts with the tape stopped, so silent,
    // and eases in as the finger gets going.
    let bend = max_bend(&out[200 * B..]);
    assert!(bend <= 10.0 * steady, "bend {bend} against {steady}");
}

/// MOTION dropping 1 → 0 while POSITION jumps 0 → 1: the finger's speed
/// keeps the head's within `INC_MAX` every block (L1).
#[test]
fn scrub_motion_drop_with_a_jump_stays_bounded() {
    let w = 4 * 48_000u32;
    let held = held_plain(&sine(48_000, 100.7, w), 48_000);
    let v = SourceView::strict(&held).unwrap();
    let most = INC_MAX as i64 * B as i64;
    let ll = loop_len(0.5, w, SourceRate::MAX) as i64;
    let mut p = TapeEngineParams {
        machine: TapeMachine::Scrub,
        size: 0.5,
        drag: 0.0,
        motion: 1.0,
        ..TapeEngineParams::default()
    };
    let mut e = fresh();
    e.set_pitch(1_200.0);
    e.note_on(60, &p, &v, SR);
    let (_, a) = play(&mut e, &p, &v, 10);
    p.motion = 0.0;
    p.position = 1.0;
    let (_, b) = play(&mut e, &p, &v, 100);
    let probes: Vec<_> = a[a.len() - 1..].iter().chain(&b).copied().collect();
    for (k, m) in moves(&probes).into_iter().enumerate() {
        assert!(m <= most + 1 && m >= -(ll + 1), "block {k}: moved {m}");
    }
}

/// A fresh note at MOTION about 0, MOTION then running backward (private #383):
/// the head turns at its loop's start, so the turn's block has an event at
/// once, in the new frame (it once wrapped as LOOP's flip, dropping the
/// finger, and read past the source's end). At SCRUB's defaults (LENGTH 1,
/// XFADE 0.1, DRAG 0.3, FINGER 0) and at a placed loop, on a C4 sine: no
/// step past the sine's own at the fastest speed it reaches.
#[test]
fn scrub_fresh_note_turns_without_a_step() {
    let period = 48_000.0 / 261.63;
    let held = held_plain(&sine(48_000, period, 48_000), 48_000);
    let v = SourceView::strict(&held).unwrap();
    for (size, position, at) in [
        (1.0, 0.0, 1e-4f32),
        (0.3, 0.4, 1e-4),
        (1.0, 0.0, 0.0),
        (1.0, 0.0, 0.02),
        (0.3, 0.4, 0.02),
    ] {
        let mut p = TapeEngineParams {
            machine: TapeMachine::Scrub,
            size,
            xfade: 0.1,
            drag: 0.3,
            position,
            motion: at,
            ..TapeEngineParams::default()
        };
        let mut e = fresh();
        e.hold();
        e.note_on(60, &p, &v, SR);
        let mut out = Vec::new();
        let mut b = [0.0; BLOCK_SIZE];
        // MOTION falls 0.4 a second, as the QA's ramp (1.2 over 3 s), to −0.6.
        for n in 0..1_200 {
            p.motion = (at - n as f32 * 0.4 * B as f32 / SR as f32).max(-0.6);
            e.render(&mut b, &p, &v, SR);
            out.extend_from_slice(&b);
        }
        assert!(out.iter().all(|y| y.is_finite()));
        // At 1.2× the sine's own speed its step is 1.2×; 2× leaves room
        // for the fades' sum.
        let steady = 1.2 * max_step(&sine(48_000, period, 4_800));
        let worst = max_step(&out);
        assert!(
            worst <= 2.0 * steady,
            "SIZE {size} FINGER {position} MOTION {at}: {worst} against {steady}"
        );
    }
}
