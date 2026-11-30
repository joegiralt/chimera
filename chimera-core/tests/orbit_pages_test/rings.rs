// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The selected ring, as an index.
fn sel(ui: &UiState) -> chimera_core::orbit::RingIdx {
    ui.location().orbit().unwrap().ring()
}

/// The NOTES line's figure: a pool of 3 on 5 hits comes round in 15, and
/// in 30 walked over one octave more (spec § 3.4).
#[test]
fn comes_round_in() {
    use chimera_core::orbit::euclid::{Fill, Steps};
    use chimera_core::orbit::ring::{Octave, Range, Ring};
    use chimera_core::orbit::walk::Pool;
    use chimera_core::ui::orbit::draw::notes_line;
    use chimera_theory::Note;
    let fill = Fill::new(Steps::new(8).unwrap(), 5, 0).unwrap();
    let mut r = Ring::new(fill, Octave::new(4).unwrap());
    let n = |x| Note::new(x).unwrap();
    r.pool = Pool::new(&[n(60), n(64), n(67)]).unwrap();
    assert_eq!(r.comes_round_in(), Some(15));
    r.range = Range::One;
    assert_eq!(r.comes_round_in(), Some(30));
    r.pool = Pool::one(n(60));
    r.range = Range::Zero;
    assert_eq!(r.comes_round_in(), Some(5));
    // DOWN as UP; PING-PONG plays its ends once: 2(L − 1), one note 1;
    // RANDOM never comes round.
    use chimera_core::orbit::walk::Walk;
    r.walk = Walk::Down;
    assert_eq!(r.comes_round_in(), Some(5));
    r.walk = Walk::PingPong;
    assert_eq!(r.comes_round_in(), Some(5), "one note");
    r.pool = Pool::new(&[n(60), n(64), n(67)]).unwrap();
    assert_eq!(r.comes_round_in(), Some(20), "lcm(4, 5)");
    r.walk = Walk::Random;
    assert_eq!(r.comes_round_in(), None);
    let (_, tail) = notes_line(&r);
    assert_eq!(tail.as_str(), "COMES ROUND IN -");
    r.walk = Walk::Up;
    // The factory ring 2: PING-PONG over 3 notes on 3 hits, 12; at
    // RANGE 1 (the contact sheet's frame 06) six notes, 30.
    let mut two = chimera_core::orbit::scene::Scene::init().rings[1].ring;
    assert_eq!(two.walk, Walk::PingPong);
    assert_eq!(two.comes_round_in(), Some(12));
    two.range = Range::One;
    assert_eq!(two.comes_round_in(), Some(30));
    // A STEP ring comes round with the ring: no figure.
    two.mode = chimera_core::orbit::ring::NoteMode::Step;
    let (head, tail) = notes_line(&two);
    assert_eq!((head.as_str(), tail.as_str()), ("STEPS 8 · HITS 3", ""));
    // The line NOTES draws.
    r.range = Range::One;
    r.pool = Pool::new(&[n(60), n(64), n(67)]).unwrap();
    let (head, tail) = notes_line(&r);
    assert_eq!(
        format!("{}{}", head.as_str(), tail.as_str()),
        "POOL 3 · HITS 5 · COMES ROUND IN 30"
    );
}

/// A STEP ring plays each step's own note, in step order, as NOTE set
/// them; OCTAVE moves them all. Through the UI, then a running ORBIT.
#[test]
fn step_ring_plays_its_steps() {
    use chimera_core::orbit::engine::OrbitKind;
    use chimera_core::orbit::ring::NoteMode;
    use chimera_hal::ButtonId::Mix;
    use chimera_hal::EncoderId::{D, F};
    let mut ui = Box::new(crate::screen::stack_ui());
    // Ring 2: E(3,8), hits on steps 0, 3 and 6.
    to_notes(&mut ui, 2);
    feed(&mut ui, Input::turn(A, -1));
    assert_eq!(sel_ring(&ui).ring.mode, NoteMode::Step);
    // Every step starts at OCTAVE's C: C4. Steps 0, 3, 6 to C, D, E.
    assert!(sel_ring(&ui).ring.notes.iter().all(|n| n.get() == 60));
    let b = sent(&mut ui, |ui| {
        feed(ui, Input::turn(F, 3).and_held(Mix));
        feed(ui, Input::turn(F, 2));
        feed(ui, Input::turn(F, 3).and_held(Mix));
        feed(ui, Input::turn(F, 4));
    });
    let notes = sel_ring(&ui).ring.notes;
    assert_eq!(
        [notes[0], notes[3], notes[6]].map(|n| n.get()),
        [60, 62, 64]
    );
    assert!(b.notes.contains(sel(&ui)), "the edit is sent");
    // VOICE: SNAP to SCALE, so A minor keeps C, D and E as they are.
    tap(&mut ui, Edit);
    tap(&mut ui, Edit);
    assert_eq!(ui.page_def().id, chimera_core::ui::orbit::ORBIT_VOICE.id);
    feed(&mut ui, Input::turn(F, -1));

    let played = |song: &chimera_core::orbit::scene::OrbitSong| {
        let mut rig = common::orbit::OrbitRig::on_init();
        *rig.song() = *song;
        rig.play(true);
        let mut out = Vec::new();
        while out.len() < 6 {
            rig.block();
            out.extend(
                rig.sent
                    .iter()
                    .filter(|e| e.ring.get() == 1 && matches!(e.kind, OrbitKind::On(_)))
                    .map(|e| e.note.get()),
            );
        }
        out
    };
    assert_eq!(played(ui.project().orbit()), [60, 62, 64, 60, 62, 64]);
    // OCTAVE up one: the same steps, an octave higher.
    feed(&mut ui, Input::turn(D, 1));
    assert_eq!(played(ui.project().orbit()), [72, 74, 76, 72, 74, 76]);
}

/// CLEAR down fills the pool (or every step) with notes of the key in the
/// ring's register, new dice each time; CLEAR up leaves one note at
/// OCTAVE's C. Each is sent as an edit of the ring's notes.
#[test]
fn clear_down_randomises_in_key() {
    use chimera_core::orbit::MAX_POOL;
    use chimera_core::orbit::ring::Range;
    use chimera_hal::ButtonId::Mix;
    use chimera_hal::EncoderId::E;
    let mut ui = Box::new(crate::screen::stack_ui());
    to_notes(&mut ui, 2);
    let key = ui.project().orbit().live().chords.key();
    let in_register = |ui: &UiState, n: u8| {
        let r = sel_ring(ui).ring;
        let lo = r.octave.low().get();
        let hi = lo + 12 * (r.range.octaves() + 1);
        (lo..hi).contains(&n) && key.contains(chimera_theory::Note::new(n).unwrap().pc())
    };
    let mut seen = Vec::new();
    for range in [Range::Zero, Range::Two] {
        let r = ui.location().orbit().unwrap().ring();
        ui.project_mut().orbit_mut().live_mut_for_test().rings[r.get() as usize]
            .ring
            .range = range;
        for _ in 0..3 {
            let b = sent(&mut ui, |ui| feed(ui, Input::turn(E, -1).and_held(Mix)));
            let s = sel_ring(&ui);
            assert!(b.notes.contains(sel(&ui)), "an EditNotes for the ring");
            assert_eq!(s.ring.pool.len(), MAX_POOL, "the pool filled");
            for n in s.ring.pool.notes() {
                assert!(in_register(&ui, n.get()), "{n} in A minor, {range:?}");
            }
            assert!(!seen.contains(&s.ring.pool), "new dice each turn");
            seen.push(s.ring.pool);
        }
    }
    // CLEAR up: one note at OCTAVE's C.
    let b = sent(&mut ui, |ui| feed(ui, Input::turn(E, 2).and_held(Mix)));
    let s = sel_ring(&ui);
    assert!(b.notes.contains(sel(&ui)));
    assert_eq!(s.ring.pool.notes(), [s.ring.octave.low()]);

    // STEP: every step.
    feed(&mut ui, Input::turn(A, -1));
    feed(&mut ui, Input::turn(E, -1).and_held(Mix));
    let s = sel_ring(&ui);
    assert!(s.ring.notes.iter().all(|n| in_register(&ui, n.get())));
    assert!(
        s.ring.notes.iter().any(|n| *n != s.ring.notes[0]),
        "random, not one note"
    );
    assert_eq!(s.ring.pool.len(), 1, "the pool untouched");
    feed(&mut ui, Input::turn(E, 1).and_held(Mix));
    let s = sel_ring(&ui);
    assert!(s.ring.notes.iter().all(|n| *n == s.ring.octave.low()));
}

/// CLEAR acts only with MIX held (the controller's ruling, ADR 0074): a
/// plain turn either way, as a slip reaching for NOTE, leaves the notes.
#[test]
fn clear_needs_mix() {
    use chimera_core::ui::orbit::draw::{OrbitFrame, focus};
    use chimera_core::ui::orbit::{ORBIT_NOTES, OrbitCell};
    use chimera_hal::ButtonId::Mix;
    use chimera_hal::EncoderId::E;
    let mut ui = Box::new(crate::screen::stack_ui());
    to_notes(&mut ui, 2);
    for mode in [0, -1] {
        feed(&mut ui, Input::turn(A, mode));
        let before = sel_ring(&ui);
        for d in [-1, 1, -5, 5] {
            feed(&mut ui, Input::turn(E, d));
            assert_eq!(sel_ring(&ui), before, "a plain turn of {d}");
        }
        let b = sent(&mut ui, |ui| feed(ui, Input::turn(E, -1).and_held(Mix)));
        assert!(b.notes.contains(sel(&ui)), "MIX + turn");
    }
    // Its focus names it over C4 / RND, its gesture under (ADR 0086).
    let r = ui.location().orbit().unwrap().ring();
    let f = OrbitFrame::new(ui.project().orbit(), ui.orbit());
    let ctx = chimera_core::ui::view::SlotCtx::read(
        &ui.project().part(ui.active_part).sound.params,
        chimera_core::addr::Op::A,
    )
    .on_ring(r);
    let fo = focus(&ORBIT_NOTES, 4, &ctx, &f, true, |_| 0.0).unwrap();
    assert_eq!((fo.label.as_str(), fo.text.as_str()), ("CLEAR", "C4 / RND"));
    assert_eq!(fo.hint, OrbitCell::Clear.hint(true));
}
