// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The table, as spec § 2 Machines lists it, laid out by ADR 0178: DECK
/// the glyph's knobs, the model page the rest.
#[test]
fn machine_table_is_pinned() {
    use chimera_core::dsp::tape_engine::TapeMachine as K;
    type C = (ParamId, &'static str, &'static str, f32);
    type Row = (K, &'static str, &'static [C], &'static [C]);
    const LEN: C = (P::SIZE, "LENGTH", "LEN", 1.0);
    const XFD: C = (P::XFADE, "XFADE", "XFD", 0.1);
    const POS: C = (P::POSITION, "POSITION", "POS", 0.0);
    // WALK (ADR 0203): DECK LENGTH, FADE, DIRECTION, POSITION, DRIFT; its
    // page TRON, XFADE and RETRIG.
    let want: [Row; 4] = [
        (
            K::Walk,
            "WALK",
            &[
                LEN,
                (P::DRAG, "FADE", "FDE", FADE_HOLD),
                (P::MODE, "DIRECTION", "DIR", 2.0),
                POS,
                (P::DRIFT, "DRIFT", "DFT", 0.0),
            ],
            &[
                (P::TRON, "TRON", "TRN", 0.0),
                XFD,
                (P::RETRIG, "RETRIG", "RTG", 0.0),
            ],
        ),
        (
            K::Stretch,
            "STRCH",
            &[
                (P::TYPE, "TYPE", "TYP", 2.0),
                (P::MOTION, "SPEED", "SPD", 0.5),
                (P::LENGTH, "LENGTH", "LEN", 77.0 / 128.0),
                (P::SIZE, "D-TIME", "DTM", 0.5),
                POS,
            ],
            &[
                (P::GRAIN, "GRAIN", "GRN", 59.0 / 128.0),
                (P::SPRAY, "SPRAY", "SPR", 51.0 / 128.0),
                (P::FINISH, "END", "END", 0.0),
            ],
        ),
        (
            K::Scrub,
            "SCRUB",
            &[
                (P::POSITION, "FINGER", "FNG", 0.0),
                (P::MOTION, "SPEED", "SPD", 0.5),
                (P::SIZE, "LENGTH", "LEN", 66.0 / 128.0),
                XFD,
                (P::DRAG, "DRAG", "DRG", 0.3),
            ],
            &[(P::KEY, "KEY", "KEY", 0.0)],
        ),
        (
            K::Wave,
            "WAVE",
            &[
                (P::POSITION, "FRAME", "FRM", 0.0),
                (P::MOTION, "SCAN", "SCN", 0.0),
                (P::SIZE, "RANGE", "RNG", 1.0),
            ],
            &[],
        ),
    ];
    let row = |c: &chimera_core::dsp::tape_engine::machine::Cell| {
        (c.id, c.label, c.short, c.default().value())
    };
    for (i, (k, page, deck, cells)) in want.into_iter().enumerate() {
        let m = &MACHINES[i];
        assert_eq!(m.machine, k);
        assert_eq!(machine(k).page, page);
        assert_eq!(m.deck.iter().map(row).collect::<Vec<_>>(), deck, "{k:?}");
        assert_eq!(m.cells.iter().map(row).collect::<Vec<_>>(), cells, "{k:?}");
        for c in m.deck.iter().chain(m.cells) {
            for word in [c.label, c.short] {
                assert!(word != "TAPE" && word != "REL", "{k:?}: {word}");
            }
            assert!(c.short.len() <= 3, "{k:?}: {}", c.short);
        }
    }
}

/// A machine's cell moved from its default (`busy` keeps every path in
/// play: TAPE on, so WOW is heard; a moving POSITION, so DRAG is): the
/// render changes, on every machine, ONE, LOOP and PING each WALK in its
/// MODE.
#[test]
fn every_cell_reads_in_the_audio() {
    let held = held_plain(&saw_with_burst(48_000, 1.0), 48_000);
    let wave = held_transwave(512, 4, |f, h| if h <= 1 + f as u32 { 0.5 } else { 0.0 });
    // WALK on each of its paths; a cell a path can't be heard on is
    // dimmed with its reason (`tape_pages_test`): XFADE off LOOP, and TRON
    // around a loop within these 400 blocks, its run-out at 8 s.
    for w in Way::ALL {
        let m = machine(w.machine());
        let model = w.machine().model();
        let heard = |id| match w {
            Way::One | Way::Tron => id != P::XFADE,
            Way::Loop => id != P::TRON,
            Way::Ping => !matches!(id, P::XFADE | P::TRON),
            _ => true,
        };
        let src = if model == TapeModel::Transwave {
            &wave
        } else {
            &held
        };
        let v = SourceView::strict(src).unwrap();
        let mut base = P {
            tape: 0.6,
            period: 109.1,
            ..P::default().with_way(w)
        };
        for (id, d) in defaults(m.machine, base.direction) {
            base.set(id, d);
        }
        base.set_way(w);
        match model {
            TapeModel::Transwave => base.motion = 0.3,
            // A loop shorter than the window, so POSITION places it.
            TapeModel::Walk if !base.direction.once() => base.size = 0.6,
            TapeModel::Scrub => base.size = 0.6,
            // A GRAIN stretch that ends inside the 400 blocks: END is heard.
            TapeModel::Stretch => base.stretch.length = 0.0,
            _ => {}
        }
        let render = |p: P, note: u8| {
            let mut e = fresh();
            e.seed(1);
            e.note_on(note, &p, &v, SR);
            let mut out = Vec::new();
            let mut b = [0.0; B];
            for n in 0..400 {
                // POSITION moves halfway through: SCRUB's DRAG follows it.
                let q = P {
                    position: if n < 200 { p.position } else { 0.6 },
                    ..p
                };
                e.render(&mut b, &q, &v, SR);
                out.extend_from_slice(&b);
                if n == 300 {
                    e.note_off();
                }
            }
            out
        };
        // KEY places the finger off C: SCRUB plays E4.
        let note = if m.machine == TapeMachine::Scrub {
            64
        } else {
            60
        };
        // RETRIG is the Instrument's: a note cutting its Part's others
        // (`tape_stream_test`'s and `tape_musical_test`'s).
        // DIRECTION is the path: each is its own row here.
        for c in m
            .deck
            .iter()
            .chain(m.cells)
            .filter(|c| !matches!(c.id, P::RETRIG | P::MODE) && heard(c.id))
        {
            let spec = TapeEngineParams::default().spec(c.id).unwrap();
            // A STRETCH cell is heard under the TYPE that plays it: CLASSIC
            // MONO for D-TIME and POSITION (ADR 0204).
            let base = if TapeEngine::stretch_only(base.kind, c.id).is_some() {
                P {
                    kind: StretchType::Mono,
                    ..base
                }
            } else {
                base
            };
            let plain = render(base, note);
            let mut p = base;
            let moved = if c.id == P::START {
                0.2
            } else if c.id == P::END {
                // Inside the 400 blocks heard.
                0.15
            } else if spec.max <= 1.0
                && matches!(
                    spec.kind,
                    chimera_core::block::ParamKind::Enum | chimera_core::block::ParamKind::Stepped
                )
            {
                1.0 - base.get(c.id)
            } else if c.id == P::SLICE {
                6.0
            } else {
                spec.min + 0.1 * (spec.max - spec.min)
            };
            p.set(c.id, moved);
            assert!(
                render(p, note) != plain,
                "{w:?}: {} moved to {moved} changes nothing",
                c.label
            );
        }
    }
}

#[test]
fn machine_defaults_list() {
    use chimera_core::dsp::tape_engine::TapeMachine as K;
    let stretch: Vec<(ParamId, f32)> = defaults(K::Stretch, Direction::Loop).collect();
    for want in [
        (P::TYPE, StretchType::Grain as u8 as f32),
        (P::MOTION, 0.5),
        (P::SIZE, 0.5),
        (P::POSITION, 0.0),
        (P::LENGTH, 77.0 / 128.0),
        (P::GRAIN, 59.0 / 128.0),
        (P::SPRAY, 51.0 / 128.0),
        (P::FINISH, 0.0),
    ] {
        assert!(stretch.contains(&want), "{want:?} in {stretch:?}");
    }
    assert!(defaults(K::Walk, Direction::Forward).any(|d| d == (P::DRAG, FADE_HOLD)));
    for m in K::ALL {
        for d in Direction::ALL {
            for (id, _) in defaults(m, d) {
                assert!(
                    ![P::MODEL, P::MODE, P::START, P::END, P::TAPE, P::AGE, P::WOW].contains(&id),
                    "{m:?} sets {id:?}"
                );
            }
        }
    }
    // WALK in LOOP's are the neutral's but LENGTH, 0.8 so POSITION moves
    // the loop.
    let n = P::default();
    assert_eq!(n.way(), Way::Loop);
    for (id, d) in defaults(K::Walk, Direction::Loop) {
        let want = if id == P::SIZE { 0.8 } else { n.get(id) };
        assert_eq!(want, d, "{id:?}");
    }
    assert_eq!(n.wow, Wow::Capstan);
}

#[test]
fn musical_snap_steps_fifths_and_fourths() {
    let mut p = PitchParams::default();
    p.set(PitchParams::SNAP, 1.0);
    assert_eq!(p.snap, Snap::Musical);
    let mut up = Vec::new();
    for _ in 0..5 {
        p.nudge(PitchParams::PITCH, 1);
        up.push(p.pitch);
    }
    assert_eq!(up, [7.0, 12.0, 19.0, 24.0, 24.0]);
    p.pitch = 0.0;
    let mut down = Vec::new();
    for _ in 0..4 {
        p.nudge(PitchParams::PITCH, -1);
        down.push(p.pitch);
    }
    assert_eq!(down, [-7.0, -12.0, -19.0, -24.0]);
    assert_eq!(musical_step(5.0, 1), 7.0);
    assert_eq!(musical_step(5.0, -1), 0.0);
    assert_eq!(musical_step(-24.0, -1), -24.0);
    assert_eq!(musical_step(-20.0, 1), -19.0);
    p.pitch = 0.0;
    p.nudge(PitchParams::PITCH, 2);
    assert_eq!(p.pitch, 12.0, "two clicks an octave");
    // FINE steps as ever under MUSICAL; CHROMATIC steps semitones.
    p.nudge(PitchParams::FINE, 3);
    assert_eq!(p.fine, 3.0);
    p.set(PitchParams::SNAP, 0.0);
    p.pitch = 5.0;
    p.nudge(PitchParams::PITCH, 1);
    assert_eq!(p.pitch, 6.0);
    p.nudge(PitchParams::PITCH, -1);
    assert_eq!(p.pitch, 5.0);
    // The snap is the cell's step only: the ratio reads PITCH as it is.
    let mut q = PitchParams {
        pitch: 5.0,
        ..PitchParams::default()
    };
    let r = q.ratio();
    q.snap = Snap::Musical;
    assert_eq!(q.ratio(), r);
}

/// The jog reads the hand's rate from the time between its turns (ADR
/// 0205): a steady 25 detents a second reads 25/128 windows a second at
/// every pass once eased in, whichever detents the 125 ms window holds;
/// backward turns run it backward; one turn alone is a detent a window.
#[test]
fn jog_speed_from_detents() {
    use chimera_core::ui::jog::{JOG_DETENT, JOG_EASE_S};
    let mut j = Jog::new();
    j.pass(chimera_hal::Ms(0), 0.3);
    let want = 25.0 * JOG_DETENT;
    let mut speeds = Vec::new();
    for ms in (1..=1_000u32).step_by(1) {
        if ms % 40 == 1 {
            j.turn(1, chimera_hal::Ms(ms));
        }
        if ms % 33 == 0 {
            j.pass(chimera_hal::Ms(ms), 0.3);
            if ms as f32 > 200.0 + 10.0 * JOG_EASE_S * 1_000.0 {
                speeds.push(j.speed().get());
            }
        }
    }
    for s in &speeds {
        assert!((s - want).abs() < 1e-4 * want, "{s} against {want}");
    }
    // A lone backward turn after a rest: a detent a window, backward.
    let mut j = Jog::new();
    j.pass(chimera_hal::Ms(0), 0.3);
    j.turn(-1, chimera_hal::Ms(300));
    for ms in (310..=500).step_by(10) {
        j.pass(chimera_hal::Ms(ms), 0.3);
    }
    let lone = -JOG_DETENT * 1_000.0 / chimera_core::ui::jog::JOG_WINDOW_MS as f32;
    assert!(
        (j.speed().get() - lone).abs() < 0.01 * -lone,
        "{}",
        j.speed().get()
    );
}

#[test]
fn jog_glides_to_stop() {
    for drag in [0.0, 0.3, 1.0] {
        let mut j = Jog::new();
        j.pass(chimera_hal::Ms(0), drag);
        // A detent every 15 ms to 106 ms, a pass every 10 ms: the hand
        // lets go, and the pass after 1.5 of its 15 ms glides.
        for now in (10..=120u32).step_by(10) {
            for t in (0..8u32).filter(|t| (now - 10..now).contains(&(1 + t * 15))) {
                j.turn(1, chimera_hal::Ms(1 + t * 15));
            }
            j.pass(chimera_hal::Ms(now), drag);
        }
        let pass_ms = 10u32;
        let mut now = 125;
        j.pass(chimera_hal::Ms(now), drag);
        let v0 = j.speed().get();
        let tau_ms = drag_s(drag) * 1_000.0;
        let mut reached = None;
        let mut moved = 0.0;
        while now < 125 + (10.0 * tau_ms) as u32 + 100 {
            now += pass_ms;
            let before = j.speed().get();
            let mv = j.pass(chimera_hal::Ms(now), drag);
            // A pass moves no more than its speed allows.
            assert!(
                mv.abs() <= before * pass_ms as f32 * 1e-3 + 1e-7,
                "drag {drag} at {now}: {mv} from {before}"
            );
            moved += mv;
            if reached.is_none() && j.speed().get() <= v0 * (-1.0f32).exp() {
                reached = Some(now - 125);
            }
        }
        let r = reached.unwrap() as f32;
        assert!(
            (r - tau_ms).abs() <= pass_ms as f32 + 0.5,
            "DRAG {drag}: {r} ms against {tau_ms}"
        );
        assert!(j.speed().get() < 1e-3 * v0);
        // A tape stopping covers its speed × τ.
        assert!((moved - v0 * tau_ms * 1e-3).abs() <= 0.1 * v0 * tau_ms * 1e-3);
    }
}

/// The head reaching END on a block's last sample ends the note there
/// (it once played on past END for ever).
#[test]
fn oneshot_ends_on_a_blocks_last_sample() {
    let held = ramp_src(6_400);
    let v = SourceView::strict(&held).unwrap();
    let p = P {
        machine: TapeMachine::Walk,
        direction: Direction::Forward,
        drag: FADE_HOLD,
        ..P::default()
    };
    let mut e = fresh();
    e.note_on(60, &p, &v, SR);
    let (out, _) = play(&mut e, &p, &v, 100);
    assert!(!e.is_active(), "100 blocks: 6 400 frames at 1 a sample");
    assert!(out[6_399].abs() <= 1.0 / END_RAMP as f32, "the ramp lands");
    let (more, _) = play(&mut e, &p, &v, 10);
    assert!(more.iter().all(|&y| y == 0.0));
}
