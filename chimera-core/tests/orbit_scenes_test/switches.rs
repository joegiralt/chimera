// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The browser editor's yes to a scene (ADR 0289) is the engine's `Held`:
/// made only while the slot reads the rev the editor sent, and what it
/// confirms is refused once the slot is written again.
#[test]
fn held_is_made_only_at_the_slots_rev() {
    use chimera_core::orbit::scene::{Refused, SlotRev};
    use chimera_core::project::Held as SceneHeld;
    let mut rig = OrbitRig::new();
    let now = rig.project.orbit().slot_rev(S[1]);
    let stale = SlotRev::new(now.get().wrapping_add(1));
    assert!(SceneHeld::check(rig.project.orbit(), S[1], stale).is_none());
    let held = SceneHeld::check(rig.project.orbit(), S[1], now).expect("the slot's rev");
    let yes = held.confirmed();
    assert!(yes.holds(rig.project.orbit()));
    rig.song().overwrite_scene(yes).expect("nothing queued");
    // Written: the rev moved, so the same witness is no proof now.
    assert!(SceneHeld::check(rig.project.orbit(), S[1], now).is_none());
    let moved = rig.project.orbit().slot_rev(S[1]);
    let old = SceneHeld::check(rig.project.orbit(), S[1], moved).expect("the new rev");
    let again = Confirmed::<SceneSlot>::unasked(rig.project.orbit(), S[1]);
    rig.song().overwrite_scene(again).expect("nothing queued");
    assert_eq!(
        rig.song().overwrite_scene(old.confirmed()),
        Err(Refused::SlotChanged)
    );
}

/// A switch queued mid-loop: the old scene plays to the boundary, the new
/// one's step 0s fire at it, in its key, and its first loop is unmutated;
/// the song takes it as playing once the view reports it. Stopped, a
/// switch lands at once.
#[test]
fn scene_switch_lands_on_the_loop() {
    let mut rig = OrbitRig::new();
    let b = with_c_in_slot_2(&mut rig);
    rig.play(true);
    rig.run_loops(1);
    rig.run(500);
    let loops = rig.view().loops;
    rig.ui.queue(S[1], rig.project.orbit_mut());
    assert_eq!(
        rig.project.orbit().live().chords.tonic,
        PitchClass::A,
        "live waits"
    );
    rig.block();
    assert_eq!(rig.view().playing, S[0]);
    assert_eq!(rig.view().cue, Some(S[1]));
    assert_eq!(
        rig.view().chord.root(),
        PitchClass::A,
        "the old scene plays"
    );
    assert_eq!(rig.project.orbit().current(), S[0]);
    assert_eq!(rig.project.orbit().queued(), Some(S[1]));
    while rig.view().loops == loops {
        assert_eq!(rig.view().playing, S[0], "to the boundary");
        assert_ne!(rig.view().chord.root(), PitchClass::C);
        rig.block();
    }
    // The boundary block: the new scene's step 0s, snapped to C.
    assert_eq!((rig.view().playing, rig.view().cue), (S[1], None));
    assert_eq!(rig.view().chord.root(), PitchClass::C);
    let ons: Vec<_> = rig
        .sent
        .iter()
        .filter(|e| matches!(e.kind, OrbitKind::On(_)))
        .collect();
    assert!(!ons.is_empty(), "step 0s fire at the boundary");
    let bass = ons.iter().find(|e| e.ring.get() == 0).expect("ring 1's");
    assert!(
        [0, 3, 7].contains(&(bass.note.get() % 12)),
        "ring 1 snaps to Cm"
    );
    assert_eq!(rig.project.orbit().current(), S[1], "the song took it");
    assert_eq!(*rig.project.orbit().live(), b, "live is the slot's copy");
    assert_eq!(rig.project.orbit().queued(), None);
    // Its first loop plays as saved, MUTATE 100 or not.
    let landed = rig.view().loops;
    while rig.view().loops == landed {
        assert_eq!(drift(rig.view()), scene_drift(&b), "unmutated");
        rig.block();
    }
    assert_ne!(drift(rig.view()), scene_drift(&b), "then it drifts");

    // Stopped: at once.
    rig.play(false);
    rig.run(4);
    rig.ui.queue(S[0], rig.project.orbit_mut());
    rig.run(2);
    assert_eq!((rig.view().playing, rig.view().cue), (S[0], None));
    assert_eq!(rig.project.orbit().current(), S[0]);
}

/// A held key on a RE-SNAP Part re-snaps when a switch lands: a landed
/// scene is a harmony change like any other.
#[test]
fn a_landed_scene_resnaps_held_keys() {
    let mut rig = OrbitRig::on_init();
    for ring in &mut rig.song().live_mut_for_test().rings {
        ring.ring.mute = true;
    }
    let mix = &mut rig.project.edit_part(PartId::ALL[0]).mix;
    mix.snap = LiveSnap::Chord;
    mix.held = Held::Resnap;
    let b = with_c_in_slot_2(&mut rig);
    assert!(b.rings.iter().all(|r| r.ring.mute));
    rig.play(true);
    rig.run(4);
    rig.key(0, 66, true);
    rig.run(2);
    let am = snap(Note::new(66).unwrap(), SnapTo::Chord(rig.view().chord)).get();
    let held = |rig: &OrbitRig| -> Vec<u8> {
        rig.inst()
            .allocator()
            .slots()
            .iter()
            .filter(|s| s.held() && s.part() == Some(PartId::ALL[0]))
            .filter_map(|s| s.note().map(|n| n.get()))
            .collect()
    };
    assert_eq!(held(&rig), [am]);
    rig.ui.queue(S[1], rig.project.orbit_mut());
    let loops = rig.view().loops;
    while rig.view().loops == loops {
        rig.block();
    }
    rig.run(2);
    let cm = snap(Note::new(66).unwrap(), SnapTo::Chord(rig.view().chord)).get();
    assert_eq!(rig.view().chord.root(), PitchClass::C);
    assert_ne!(cm, am, "C's chord moves F# elsewhere");
    assert_eq!(held(&rig), [cm], "the held key re-snapped");
}

/// An edit while a switch waits goes to the playing scene, and is heard
/// at once; the switch then lands its slot as saved, and `live` becomes a
/// copy of it (interim ruling, ADR 0077).
#[test]
fn edits_while_queued_play_in_the_playing_scene() {
    let run = |edit: bool| {
        let mut rig = OrbitRig::new();
        with_c_in_slot_2(&mut rig);
        rig.play(true);
        rig.run_loops(1);
        rig.run(300);
        rig.ui.queue(S[1], rig.project.orbit_mut());
        rig.run(2);
        if edit {
            for r in &mut rig.song().live_mut_for_test().rings {
                r.ring.mute = true;
            }
        }
        let loops = rig.view().loops;
        let mut old = Vec::new();
        while rig.view().loops == loops {
            rig.block();
            if rig.view().loops == loops {
                old.push(rig.sent.clone());
            }
        }
        (rig, old)
    };
    let (control, old_control) = run(false);
    let (edited, old_edited) = run(true);
    let ons = |old: &[Vec<OrbitEvent>]| {
        old.iter()
            .flatten()
            .filter(|e| matches!(e.kind, OrbitKind::On(_)))
            .count()
    };
    assert!(ons(&old_control) > 0);
    assert_eq!(ons(&old_edited), 0, "the mute is heard before the boundary");
    for rig in [&control, &edited] {
        let song = rig.project.orbit();
        assert_eq!(rig.view().chord.root(), PitchClass::C, "the slot lands");
        assert_eq!(song.current(), S[1]);
        assert_eq!(*song.live(), *song.scene(S[1]), "live is the slot's copy");
    }
}

/// Queuing leaves `live` alone; turning SCENE back to the playing scene
/// before the boundary cancels the switch: nothing is lost, and the loop
/// goes on, mutating, with no relaunch.
#[test]
fn turning_back_cancels_the_switch() {
    let mut rig = OrbitRig::new();
    for r in &mut rig.song().live_mut_for_test().rings {
        r.set(SceneRing::MUTATE, 100.0);
    }
    with_c_in_slot_2(&mut rig);
    rig.play(true);
    rig.run_loops(1);
    rig.run(300);
    rig.song().live_mut_for_test().chords.tonic = PitchClass::E;
    rig.run(2);
    let before = *rig.project.orbit().live();
    rig.ui.queue(S[1], rig.project.orbit_mut());
    assert_eq!(
        *rig.project.orbit().live(),
        before,
        "queuing copies nothing"
    );
    rig.run(2);
    assert_eq!(rig.view().cue, Some(S[1]));
    rig.ui.queue(S[0], rig.project.orbit_mut());
    assert_eq!(rig.project.orbit().queued(), None, "cancelled");
    rig.run(2);
    assert_eq!((rig.view().playing, rig.view().cue), (S[0], None));
    let loops = rig.view().loops;
    let mut last = drift(rig.view());
    while rig.view().loops == loops {
        last = drift(rig.view());
        rig.block();
    }
    assert_eq!(rig.view().playing, S[0]);
    assert_eq!(rig.view().chord.root(), PitchClass::E, "the edit stands");
    assert_ne!(drift(rig.view()), last, "mutated on: no relaunch");
    let song = rig.project.orbit();
    assert_eq!((song.current(), song.queued()), (S[0], None));
    assert_eq!(song.live().chords.tonic, PitchClass::E);
    assert_eq!(
        scene_drift(song.live()),
        drift(rig.view()),
        "drift absorbed"
    );
}

/// A view from before a switch lands nothing: away to 2 and landed, back
/// to 1, a stale view playing 1 (one that hasn't applied the switch back)
/// leaves 1 queued; only a view that has applied it lands it. Landing on
/// `playing == queued` would not.
#[test]
fn a_stale_view_lands_nothing() {
    let mut ui = in_orbit();
    to_scn(&mut ui);
    let view = |playing: usize, acked: LogSeq| OrbitView {
        playing: S[playing],
        acked,
        ..OrbitView::default()
    };
    feed(&mut ui, Input::turn(A, 1));
    let stale = ui.orbit().log().head();
    ui.set_orbit_view(&view(1, ui.orbit().log().head()));
    assert_eq!(ui.project().orbit().current(), S[1]);
    feed(&mut ui, Input::turn(A, -1));
    assert_eq!(ui.project().orbit().queued(), Some(S[0]));
    ui.set_orbit_view(&view(0, stale));
    assert_eq!(
        ui.project().orbit().queued(),
        Some(S[0]),
        "stale: not landed"
    );
    assert_eq!(ui.project().orbit().current(), S[1]);
    ui.set_orbit_view(&view(0, ui.orbit().log().head()));
    assert_eq!(ui.project().orbit().current(), S[0]);
}

/// Through the real triple buffers, playing: SCENE away and back before
/// the loop ends cancels the switch. The runner never leaves the playing
/// scene, and nothing lands: the song keeps it, and `live` as it was.
#[test]
fn a_switch_turned_back_lands_nothing() {
    let mut ui = in_orbit();
    to_scn(&mut ui);
    let mut rig = ShellRig::new(ui);
    rig.b6();
    rig.until(|v| v.running && v.loops >= 1);
    rig.idle(1);
    let live = *rig.ui.project().orbit().live();
    let (loops, from) = (rig.view().loops, rig.views.len());
    rig.frame(Input::turn(A, 1), 1);
    for _ in 0..20 {
        rig.idle(1);
    }
    assert_eq!(rig.view().cue, Some(S[1]), "the runner holds it");
    rig.frame(Input::turn(A, -1), 1);
    assert_eq!(rig.view().loops, loops, "back before the boundary");
    assert_eq!(rig.ui.project().orbit().queued(), None);
    // Taken at once as a cancel, not cued as a re-landing of 1: a `Keep`,
    // applied with nothing left to adopt.
    assert_eq!(rig.ui.orbit().awaiting(), Some(SceneCmd::Keep(S[0])));
    let head = rig.ui.orbit().log().head();
    assert_eq!((rig.view().cue, rig.view().acked), (None, head));
    while rig.view().loops < loops + 2 {
        rig.idle(1);
        let song = rig.ui.project().orbit();
        assert_eq!((song.current(), song.queued()), (S[0], None));
        // No relaunch at a boundary: nothing is cued there.
        assert_eq!(rig.view().cue, None);
    }
    assert!(rig.views[from..].iter().all(|v| v.playing == S[0]));
    assert_eq!(*rig.ui.project().orbit().live(), live, "nothing landed");
}

/// Through the real triple buffers, stopped: the runner adopts 2 between
/// the UI's view read and its keys, which turn SCENE back to 1 (a cancel,
/// as the UI sees it) and then on to 2 again, a newer command. The views
/// that follow read `playing` 2 with the newer commands unapplied: stale,
/// they land nothing. Only a view that has applied them lands 2.
#[test]
fn a_stale_view_through_the_buffers_lands_nothing() {
    let mut ui = in_orbit();
    to_scn(&mut ui);
    let mut rig = ShellRig::new(ui);
    rig.frame(Input::turn(A, 1), 0);
    let r1 = rig.ui.orbit().log().head();
    rig.late(1, Input::turn(A, -1), 0);
    assert_eq!((rig.view().playing, rig.view().acked), (S[1], r1));
    assert_eq!(rig.ui.project().orbit().current(), S[0], "unseen");
    assert_eq!(rig.ui.project().orbit().queued(), None, "cancelled");
    rig.frame(Input::turn(A, 1), 0);
    assert_eq!(rig.ui.project().orbit().queued(), Some(S[1]));
    assert_ne!(rig.ui.orbit().log().head(), r1);
    for _ in 0..3 {
        rig.idle(0);
        let song = rig.ui.project().orbit();
        assert_eq!((song.current(), song.queued()), (S[0], Some(S[1])), "stale");
    }
    rig.idle(1);
    rig.idle(0);
    let song = rig.ui.project().orbit();
    assert_eq!((song.current(), song.queued()), (S[1], None), "its own rev");
    assert_eq!(rig.view().acked, rig.ui.orbit().log().head());
}

/// The cancel race (ADR 0077): playing, the runner adopts 2 at the
/// boundary between the UI's view read and its turn back to 1. The UI
/// never saw 2 land, so the turn is a cancel to it, and its song never
/// leaves 1; the runner plays 2 for one loop, then takes 1 back at the
/// next boundary. Nothing is lost: `live` is 1's as it was.
#[test]
fn the_cancel_race_plays_the_switch_one_loop() {
    let mut ui = in_orbit();
    to_scn(&mut ui);
    let mut rig = ShellRig::new(ui);
    rig.b6();
    rig.until(|v| v.running && v.loops >= 1);
    // A loop's length in blocks, boundary to boundary.
    let at = |rig: &ShellRig| rig.views.len();
    let loops = rig.view().loops;
    rig.until(|v| v.loops != loops);
    let start = at(&rig);
    let loops = rig.view().loops;
    rig.until(|v| v.loops != loops);
    let len = at(&rig) - start;
    let live = *rig.ui.project().orbit().live();

    let start = at(&rig);
    rig.frame(Input::turn(A, 1), 1);
    while at(&rig) < start + len - 10 {
        rig.idle(1);
    }
    assert_eq!(rig.view().playing, S[0]);
    rig.late(20, Input::turn(A, -1), 0);
    assert_eq!(rig.view().playing, S[1], "adopted, unseen");
    let song = rig.ui.project().orbit();
    assert_eq!((song.current(), song.queued()), (S[0], None));

    let loops = rig.view().loops;
    let from = at(&rig);
    while rig.view().loops < loops + 1 {
        rig.idle(1);
        assert_eq!(rig.ui.project().orbit().current(), S[0]);
    }
    assert!(
        rig.views[from..at(&rig) - 1]
            .iter()
            .all(|v| v.playing == S[1]),
        "one loop of 2"
    );
    assert_eq!(rig.view().playing, S[0], "then 1 again");
    rig.idle(1);
    let song = rig.ui.project().orbit();
    assert_eq!((song.current(), song.queued()), (S[0], None));
    assert_eq!(*song.live(), live, "nothing lost");
}

/// The cancel race's second boundary, where the runner adopts `live`
/// back (a `Live` cue), falls between a frame's view read and its publish
/// of a NOTE edit. The edit reaches the runner, and no drift takes it back
/// out of `live` once the UI lands its turn back. (A HITS edit hides the
/// hole: a new fill re-lays the hits with or without the edit.)
#[test]
fn an_edit_across_the_live_adoption_is_kept() {
    let mut ui = in_orbit();
    to_scn(&mut ui);
    // Slot 2 loops as long as slot 1: scene 1 in C.
    let song = ui.project_mut().orbit_mut();
    let one = *song.live();
    song.live_mut_for_test().chords.tonic = PitchClass::C;
    let c = Confirmed::<SceneSlot>::unasked(song, S[1]);
    song.overwrite_scene(c).expect("nothing queued");
    *song.live_mut_for_test() = one;
    let mut rig = ShellRig::new(ui);
    rig.b6();
    rig.until(|v| v.running && v.loops >= 1);
    let at = |rig: &ShellRig| rig.views.len();
    let loops = rig.view().loops;
    rig.until(|v| v.loops != loops);
    let start = at(&rig);
    let loops = rig.view().loops;
    rig.until(|v| v.loops != loops);
    let len = at(&rig) - start;

    // The cancel race: 2 adopted unseen, SCENE back to 1 cues `live`.
    let start = at(&rig);
    rig.frame(Input::turn(A, 1), 1);
    while at(&rig) < start + len - 10 {
        rig.idle(1);
    }
    rig.late(20, Input::turn(A, -1), 0);
    assert_eq!((rig.view().playing, rig.view().cue), (S[1], None));
    rig.idle(1);
    assert_eq!(rig.view().cue, Some(S[0]), "`live` cued back");

    // A NOTE edit read before the boundary, published after it.
    let loops = rig.view().loops;
    let start = rig.views.iter().position(|v| v.loops == loops).unwrap();
    while at(&rig) < start + len - 10 {
        rig.idle(1);
    }
    assert_eq!(rig.view().cue, Some(S[0]), "still cued");
    let ring = &mut rig.ui.project_mut().orbit_mut().live_mut_for_test().rings[1];
    ring.set_chip(0, Note::new(50).unwrap());
    let edited = ring.ring.pool;
    rig.late(20, Input::default(), 0);
    assert_ne!(rig.view().loops, loops, "the boundary fell in the frame");
    assert_eq!(rig.view().playing, S[0]);
    for _ in 0..4 {
        rig.idle(1);
    }
    let song = rig.ui.project().orbit();
    assert_eq!((song.current(), song.queued()), (S[0], None));
    assert_eq!(
        rig.view().rings[1].pool,
        edited,
        "the runner plays the edit"
    );
    assert_eq!(song.live().rings[1].ring.pool, edited, "`live` keeps it");
}

/// Through the real triple buffers, playing: in the cancel race's window
/// (2 adopted unseen, SCENE back to 1), SCENE on to 2 again queues 2 under
/// a new rev. The views still read 2 under the old rev for the rest of
/// that loop, and land nothing; at the next boundary the runner adopts the
/// new rev, 2 again from its slot, and its view lands it (ADR 0077).
#[test]
fn requeued_in_the_cancel_window_lands_on_the_next_loop() {
    let mut ui = in_orbit();
    to_scn(&mut ui);
    let mut rig = ShellRig::new(ui);
    rig.b6();
    rig.until(|v| v.running && v.loops >= 1);
    let at = |rig: &ShellRig| rig.views.len();
    let loops = rig.view().loops;
    rig.until(|v| v.loops != loops);
    let start = at(&rig);
    let loops = rig.view().loops;
    rig.until(|v| v.loops != loops);
    let len = at(&rig) - start;

    let start = at(&rig);
    rig.frame(Input::turn(A, 1), 1);
    let r1 = rig.ui.orbit().log().head();
    while at(&rig) < start + len - 10 {
        rig.idle(1);
    }
    rig.late(20, Input::turn(A, -1), 0);
    assert_eq!((rig.view().playing, rig.view().acked), (S[1], r1));
    rig.frame(Input::turn(A, 1), 1);
    let r3 = rig.ui.orbit().log().head();
    assert_ne!(r3, r1);
    let song = rig.ui.project().orbit();
    assert_eq!((song.current(), song.queued()), (S[0], Some(S[1])));

    let loops = rig.view().loops;
    while rig.view().loops == loops {
        let v = rig.view();
        assert_eq!((v.playing, v.acked, v.cue), (S[1], r3, Some(S[1])));
        let song = rig.ui.project().orbit();
        assert_eq!((song.current(), song.queued()), (S[0], Some(S[1])), "stale");
        rig.idle(1);
    }
    let v = rig.view();
    assert_eq!((v.playing, v.acked, v.cue), (S[1], r3, None), "adopted");
    rig.idle(1);
    let song = rig.ui.project().orbit();
    assert_eq!((song.current(), song.queued()), (S[1], None));
    assert_eq!(*song.live(), *song.scene(S[1]), "landed from its slot");
}
