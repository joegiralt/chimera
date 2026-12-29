// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn oneshot_plays_once() {
    let held = ramp_src(10_000);
    let v = SourceView::strict(&held).unwrap();
    for (start, end, note, inc) in [
        (0.2, 0.6, 60, 1.0f32),
        (0.6, 0.2, 60, 1.0),
        (0.2, 0.6, 72, 2.0),
    ] {
        let p = P {
            machine: TapeMachine::Walk,
            direction: Direction::Forward,
            drag: FADE_HOLD,
            start,
            end,
            ..P::default()
        };
        let mut e = fresh();
        e.note_on(note, &p, &v, SR);
        let (out, probes) = play(&mut e, &p, &v, 100);
        let want = 4_000.0 / inc;
        let n = sounding(&out) as f32;
        assert!(
            (n - want).abs() <= 1.0,
            "{start}..{end}: {n} against {want}"
        );
        assert!(!e.is_active());
        assert!(out[n as usize..].iter().all(|&y| y == 0.0));
        // The head runs START → END, once.
        let heads: Vec<i64> = probes[..(n as usize / B)]
            .iter()
            .map(|p| p.head as i64)
            .collect();
        let up = end > start;
        assert!(heads.windows(2).all(|w| (w[1] > w[0]) == up));
        // It reads the ramp from START: rising forward, falling reversed.
        let mid = &out[1_000..1_100];
        assert_eq!(mid[50] > mid[0], up, "{start}..{end}");
    }
}

/// `blocks` of a TAPE voice on INIT as WALK in `mode` with FADE `fade`, its
/// key up after `off` blocks (if any): its output, and the block it went
/// idle.
fn voice_run(
    (mode, fade): (Direction, f32),
    off: Option<usize>,
    blocks: usize,
) -> (Vec<f32>, Option<usize>) {
    let mut s = Sound::init(EngineType::Tape);
    (
        s.params.tape_mut().expect("a TAPE Sound").direction,
        s.params.tape_mut().expect("a TAPE Sound").drag,
    ) = (mode, fade);
    // As a DIRECTION turn onto once through writes it: the whole window.
    if mode.once() {
        s.params.tape_mut().expect("a TAPE Sound").size = 1.0;
    }
    let mut r = Rig::new(SR);
    r.note_on(
        MidiNote::new(60).unwrap(),
        Velocity::new(100).unwrap(),
        &s.params,
    );
    let (mut out, mut idle) = (Vec::new(), None);
    let mut b = [0.0; B];
    for n in 0..blocks {
        if Some(n) == off {
            r.note_off();
        }
        r.render(&mut b, &s.params, &s.mod_state);
        out.extend_from_slice(&b);
        if idle.is_none() && !r.is_active() {
            idle = Some(n);
        }
    }
    (out, idle)
}

#[test]
fn oneshot_ignores_note_off() {
    // The rig's second of 24 kHz saw at note 60, ROOT C4: 1 s.
    let end_block = SR as usize / B;
    let one = (Direction::Forward, FADE_HOLD);
    let (held, idle) = voice_run(one, None, end_block + 20);
    let (released, idle_r) = voice_run(one, Some(8), end_block + 20);
    assert!(held.iter().any(|&y| y.abs() > 1e-3));
    for (i, (a, b)) in held.iter().zip(&released).enumerate() {
        assert_eq!(a.to_bits(), b.to_bits(), "sample {i}");
    }
    let idle = idle.expect("ends at END");
    assert_eq!(idle_r, Some(idle));
    assert!(
        idle.abs_diff(end_block) <= 1,
        "idle at {idle}, END at {end_block}"
    );
    // LOOP lets go at key up (its INIT envelope's release).
    let (_, idle_loop) = voice_run((Direction::Loop, 0.3), Some(8), end_block + 20);
    assert!(idle_loop.is_some_and(|n| n < end_block));
    // ONE under a FADE short of HOLD lets go like TRON: through FADE.
    let (_, idle_fade) = voice_run((Direction::Forward, 0.3), Some(8), end_block + 20);
    assert!(idle_fade.is_some_and(|n| n < end_block));
}

#[test]
fn oneshot_end_is_click_free() {
    let held = sine_src(48_000);
    let v = SourceView::strict(&held).unwrap();
    for (start, end) in [(0.1, 0.5013), (0.5013, 0.1)] {
        let p = P {
            machine: TapeMachine::Walk,
            direction: Direction::Forward,
            drag: FADE_HOLD,
            start,
            end,
            ..P::default()
        };
        let mut e = fresh();
        e.note_on(60, &p, &v, SR);
        let (out, _) = play(&mut e, &p, &v, 400);
        let n = sounding(&out);
        // The last 48 samples ramp to 0, a smoothstep.
        for k in 0..END_RAMP as usize {
            let left = END_RAMP as usize - k;
            let x = left as f32 / END_RAMP as f32;
            let y = out[n - left].abs();
            assert!(
                y <= x * x * (3.0 - 2.0 * x) + 1e-3,
                "{left} before the end: {y}"
            );
        }
        let steady = max_step(&sine(48_000, 100.7, 4_800));
        let worst = max_step(&out[B..]);
        assert!(worst <= 4.0 * steady, "{worst} against {steady}");
    }
}

#[test]
fn slices_are_exact() {
    for w in [64u32, 1_000, 1_023, 48_001] {
        for dir in [Dir::Fwd, Dir::Rev] {
            let win = Window {
                lo: 7,
                hi: 7 + w,
                dir,
            };
            let mut seen = Vec::new();
            for k in 0..16u8 {
                let s = slice_bounds(win, Slice::At(k), 0);
                let j = if dir == Dir::Rev { 15 - k } else { k } as u64;
                let edge = |j: u64| 7 + (j * w as u64 / 16) as u32;
                assert_eq!(
                    (s.lo, s.hi, s.dir),
                    (edge(j), edge(j + 1), dir),
                    "W {w} slice {k}"
                );
                seen.push((s.lo, s.hi));
            }
            seen.sort();
            assert_eq!(seen[0].0, 7);
            assert_eq!(seen[15].1, 7 + w);
            assert!(
                seen.windows(2).all(|p| p[0].1 == p[1].0),
                "W {w}: gap or overlap"
            );
            if dir == Dir::Rev {
                assert_eq!(
                    slice_bounds(win, Slice::At(0), 0).hi,
                    7 + w,
                    "slice 1 is the top"
                );
            }
        }
    }
    // A window shorter than 16 frames (START at a source's edge): no
    // slice is empty, and each stays inside it.
    for w in 1..16u32 {
        for dir in [Dir::Fwd, Dir::Rev] {
            let win = Window { lo: 0, hi: w, dir };
            for k in 0..16u8 {
                let s = slice_bounds(win, Slice::At(k), 0);
                assert!(s.lo < s.hi && s.hi <= w, "W {w} slice {k}: {s:?}");
            }
        }
    }
    let win = Window {
        lo: 0,
        hi: 1_600,
        dir: Dir::Fwd,
    };
    assert_eq!(slice_bounds(win, Slice::Off, 60), win);
    for v in 0..18 {
        let s = Slice::of(v as f32);
        assert_eq!(
            s,
            match v {
                0 => Slice::Off,
                1 => Slice::Note,
                k => Slice::At(k - 2),
            }
        );
    }
}

#[test]
#[ignore = "SLICE is on hold (ADR 0199, tape-slice, #748): no note plays it until it returns"]
fn slice_note_picks_without_transposing() {
    let win = Window {
        lo: 0,
        hi: 1_600,
        dir: Dir::Fwd,
    };
    for (note, k) in [
        (60u8, 0u32),
        (75, 15),
        (76, 0),
        (59, 15),
        (SLICE_NOTE_BASE + 4, 4),
    ] {
        let s = slice_bounds(win, Slice::Note, note);
        assert_eq!((s.lo, s.hi), (k * 100, k * 100 + 100), "note {note}");
    }
    let held = sine_src(96_000);
    let v = SourceView::strict(&held).unwrap();
    let inc_of = |slice: u8, note: u8, pitch: f32| {
        let p = P {
            machine: TapeMachine::Walk,
            direction: Direction::Forward,
            drag: FADE_HOLD,
            slice: chimera_core::dsp::tape_engine::SliceCode::new(slice),
            ..P::default()
        };
        let mut e = fresh();
        e.set_pitch(pitch);
        e.note_on(note, &p, &v, SR);
        play(&mut e, &p, &v, 2);
        e.inc_now().unwrap()
    };
    // SLICE NOTE: every note at ROOT's pitch (C4, 48 kHz: 1), within 0.1
    // cent; PITCH still applies.
    let cent = 2f32.powf(0.1 / 1_200.0) - 1.0;
    for note in [0u8, 36, 59, 60, 61, 75, 76, 127] {
        let i = inc_of(1, note, 0.0);
        assert!((i - 1.0).abs() <= cent, "note {note}: {i}");
        let i = inc_of(1, note, 1_200.0);
        assert!((i - 2.0).abs() <= 2.0 * cent, "note {note} +12: {i}");
    }
    // SLICE 5 (its value 6): the note transposes.
    assert!((inc_of(6, 72, 0.0) - 2.0).abs() <= 2.0 * cent);
    assert!((inc_of(6, 48, 0.0) - 0.5).abs() <= cent);
}
