// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn models_keep_their_codes() {
    use TapeModel as M;
    for (m, c) in [
        (M::Walk, 0),
        (M::Transwave, 3),
        (M::Scrub, 4),
        (M::Stretch, 5),
    ] {
        assert_eq!(m.disk_code(), c);
        assert_eq!(M::from_disk_code(c), Some(m));
    }
    for c in [1, 2, 6, 7] {
        assert_eq!(M::from_disk_code(c), None, "{c} is retired");
    }
    assert_eq!(M::ALL, [M::Walk, M::Stretch, M::Scrub, M::Transwave]);
    // MODEL's value is the machine's place; the disk keeps the model's
    // code, and WALK's DIRECTION's in MODE (ADR 0203).
    use chimera_core::dsp::tape_engine::TapeMachine as K;
    for (i, k) in K::ALL.into_iter().enumerate() {
        assert_eq!(k.index() as usize, i);
        assert_eq!(K::from_index(MachineIndex(i as u8)), k);
        let mut p = P::default();
        p.set(P::MODEL, i as f32);
        assert_eq!(p.get(P::MODEL), i as f32);
        assert_eq!((p.model(), p.machine()), (k.model(), k));
        assert_eq!(K::of(k.model()), k);
    }
    assert_eq!(K::from_index(MachineIndex(200)), K::Wave);
    for (m, c) in [
        (Direction::Loop, 1),
        (Direction::Ping, 2),
        (Direction::Forward, 3),
        (Direction::Reverse, 4),
    ] {
        assert_eq!(m.disk_code(), c);
        assert_eq!(Direction::from_disk_code(c), Some(m));
    }
    assert_eq!(Direction::from_disk_code(0), None, "ONE is retired");
}

/// A TAPE block record: `(id, raw)` entries.
fn block(entries: &[(u8, [u8; 4])]) -> Vec<u8> {
    let mut b = vec![34u8];
    for (id, raw) in entries {
        b.push(*id);
        b.extend_from_slice(raw);
    }
    b
}

/// Every (MODEL, MODE) code pair a file can hold loads as one machine and
/// saves as the file had it, off WALK too (ADR 0189). A retired MODEL
/// saves as its WALK machine, and that file round-trips.
#[test]
fn every_model_and_mode_code_round_trips() {
    use chimera_core::dsp::tape_engine::TapeMachine as K;
    use chimera_core::storage::RecordTag;
    use common::codec_util::{decode, encode, fix_crc, record_offsets, sound_file};
    let neutral = encode(&Sound::neutral(EngineType::Tape));
    // Sparse, as the encoder writes it: LOOP's codes are the neutral's. The
    // TAPE record goes after the engine's, where the encoder puts a block.
    let file = |model: u8, mode: u8| {
        let mut e = vec![];
        if model != 0 {
            e.push((0, u32::from(model).to_le_bytes()));
        }
        if mode != 1 {
            e.push((15, u32::from(mode).to_le_bytes()));
        }
        if e.is_empty() {
            return neutral.clone();
        }
        let one = sound_file(&[(RecordTag::Block, block(&e))]);
        let at = record_offsets(&neutral)[1];
        let mut f = neutral[..at].to_vec();
        f.extend_from_slice(&one[28..one.len() - 4]);
        f.extend_from_slice(&neutral[at..]);
        fix_crc(&mut f);
        f
    };
    let _ = K::Walk;
    // MODE ONE (0) is FORWARD; 3 and 4 FORWARD and REVERSE.
    let play = [Way::One, Way::Loop, Way::Ping, Way::One, Way::One];
    for model in 0..=7u8 {
        for mode in 0..=4u8 {
            let f = file(model, mode);
            let s = decode(&f).unwrap();
            let want = match model {
                0 => play[usize::from(mode)],
                1 => Way::Loop,
                2 => Way::Ping,
                3 => Way::Wave,
                4 => Way::Scrub,
                5 => Way::Stretch,
                6 => Way::Tron,
                _ => Way::One,
            };
            assert_eq!(s.params.tape().way(), want, "MODEL {model} MODE {mode}");
            let saved = encode(&s);
            match (model, mode) {
                (1 | 2 | 6 | 7, _) | (_, 0) => {
                    let again = decode(&saved).unwrap();
                    assert!(again.bits_eq(&s), "MODEL {model} MODE {mode}");
                    assert_eq!(encode(&again), saved, "MODEL {model} MODE {mode}");
                }
                _ => assert_eq!(saved, f, "MODEL {model} MODE {mode}"),
            }
        }
    }
}

#[test]
fn reverse_code_loads_as_loop_swapped() {
    let load = |payload: &[u8]| {
        let mut s = Sound::init(EngineType::Tape);
        decode_block(payload, MIGRATIONS, TRANSLATIONS, Some(&mut s.params)).unwrap();
        *s.params.tape()
    };
    let t = load(&block(&[
        (0, 1u32.to_le_bytes()),
        (1, 0.1f32.to_le_bytes()),
        (2, 0.7f32.to_le_bytes()),
    ]));
    assert_eq!(t.model(), TapeModel::Walk);
    assert_eq!((t.start, t.end), (0.7, 0.1));
    // Sparse: the base START 0, END 1, swapped after the writes.
    let t = load(&block(&[(0, 1u32.to_le_bytes())]));
    assert_eq!(t.model(), TapeModel::Walk);
    assert_eq!((t.start, t.end), (1.0, 0.0));
    // A live code is untouched.
    let t = load(&block(&[
        (0, 5u32.to_le_bytes()),
        (1, 0.1f32.to_le_bytes()),
    ]));
    assert_eq!((t.model(), t.start, t.end), (TapeModel::Stretch, 0.1, 1.0));
}

/// ONESHOT (7), LOOP (0), PING-PONG (2) and REVERSE (1) load as WALK
/// (ADR 0170): ONE with FADE HOLD, LOOP and PING keeping their DRAG, and
/// LOOP with END before START.
#[test]
fn play_loads_old_codes() {
    let load = |payload: &[u8]| {
        let mut s = Sound::init(EngineType::Tape);
        decode_block(payload, MIGRATIONS, TRANSLATIONS, Some(&mut s.params)).unwrap();
        *s.params.tape()
    };
    let code = |c: u32| (0, c.to_le_bytes());
    let drag = (9, 0.6f32.to_le_bytes());
    let slice = (13, 1u32.to_le_bytes());
    let t = load(&block(&[code(7), drag, slice]));
    assert_eq!(t.way(), Way::One);
    assert_eq!(t.drag, FADE_HOLD);
    assert!(hold(&t));
    assert_eq!(t.slice.code(), 0, "SLICE loads and is ignored");
    let t = load(&block(&[code(0), drag]));
    assert_eq!((t.way(), t.drag), (Way::Loop, 0.6));
    let t = load(&block(&[code(2), drag]));
    assert_eq!((t.way(), t.drag), (Way::Ping, 0.6));
    let t = load(&block(&[code(1), drag]));
    assert_eq!((t.way(), t.drag), (Way::Loop, 0.6));
    assert!(t.end < t.start);
    // A file of today names MODE itself: ONE keeps its own DRAG.
    let t = load(&block(&[code(0), (15, 0u32.to_le_bytes()), drag]));
    assert_eq!((t.way(), t.drag), (Way::One, 0.6));
}

#[test]
fn fade_releases_loop_and_ping() {
    let held = sine_src(48_000);
    let v = SourceView::strict(&held).unwrap();
    for mode in [Direction::Loop, Direction::Ping] {
        let run = |drag: f32| {
            let p = P {
                direction: mode,
                drag,
                size: 0.5,
                ..P::default()
            };
            let mut e = fresh();
            e.note_on(60, &p, &v, SR);
            let mut out = play(&mut e, &p, &v, 100).0;
            e.note_off();
            out.extend(play(&mut e, &p, &v, 400).0);
            (out, e.is_active())
        };
        let (short, on) = run(0.0);
        let (long, _) = run(0.8);
        assert!(!on, "{mode:?}: the 10 ms fade ends the note");
        let at = 100 * B;
        assert_eq!(short[..at], long[..at], "{mode:?}: before note-off");
        let tail = |x: &[f32]| {
            x[at + 40 * B..at + 44 * B]
                .iter()
                .map(|y| y.abs())
                .sum::<f32>()
        };
        assert!(
            tail(&short) < 0.05 * tail(&long),
            "{mode:?}: FADE sets the tail"
        );
    }
}

/// HOLD is FADE's last step in MODE ONE only: in LOOP and PING no DRAG
/// gives it, and DRAG's top renders its 500 ms.
#[test]
fn hold_only_in_one() {
    let mut p = P::default();
    for mode in [Direction::Loop, Direction::Ping] {
        p.direction = mode;
        for d in [0.0, 0.3, 0.99, 1.0] {
            p.drag = d;
            assert!(!hold(&p), "{mode:?} at {d}");
        }
        assert!((drag_s(1.0) - 0.5).abs() < 1e-5);
    }
    p.set_way(Way::One);
    p.drag = 0.99;
    assert!(!hold(&p));
    p.drag = FADE_HOLD;
    assert!(hold(&p));
    // Only WALK has MODEs.
    p.set_way(Way::Tron);
    assert!(!hold(&p));
    assert_eq!(fade_default(Direction::Forward), FADE_HOLD);
    for mode in [Direction::Loop, Direction::Ping] {
        assert_eq!(fade_default(mode), 0.3);
        assert!((drag_s(fade_default(mode)) - 0.032).abs() < 1e-3);
    }
}
