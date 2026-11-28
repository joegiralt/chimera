// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The cells' edits and MIX + B*n*'s MUTE reach the slot as `live` takes
/// them; drift, never.
#[test]
fn cell_edits_reach_the_slot() {
    use chimera_core::ui::orbit::{ORBIT_CHRD, OrbitUi};
    let mut ui = in_orbit();
    feed(&mut ui, Input::press(Plus));
    feed(&mut ui, Input::press(Plus));
    assert_eq!(ui.page_def().id, ORBIT_CHRD.id);
    feed(&mut ui, Input::turn(B, 2)); // DEGREE
    OrbitUi::mute(RingIdx::ALL[4], ui.project_mut());
    let song = ui.project().orbit();
    assert!(!song.live().rings[4].ring.mute, "ring 5 unmuted");
    assert_eq!(*song.live(), *song.scene(S[0]));
    assert_ne!(*song.live(), Scene::init(), "edited");
    assert!(!song.edited(), "nothing for RELOAD to restart");
}

/// An edit while a switch waits, through the page: it goes to the playing
/// scene's slot, and comes back with it.
#[test]
fn an_edit_while_queued_reaches_the_playing_slot() {
    let ui = in_orbit();
    let mut rig = ShellRig::new(ui);
    rig.b6();
    rig.until(|v| v.running);
    rig.frame(Input::turn(E, 1), 1); // SCENE → 2, queued
    assert_eq!(rig.ui.project().orbit().queued(), Some(S[1]));
    rig.frame(Input::turn(B, -9), 1); // KEY A → C
    let song = rig.ui.project().orbit();
    assert_eq!(song.queued(), Some(S[1]), "still waiting");
    assert_eq!(
        slot(&rig.ui, 0).chords.tonic,
        PitchClass::C,
        "scene 1's slot"
    );
    assert_eq!(slot(&rig.ui, 1), Scene::neutral(), "not the queued one");
    rig.until(|v| v.playing == S[1] && v.cue.is_none());
    rig.idle(1);
    switch(&mut rig, -1);
    assert_eq!(rig.ui.project().orbit().live().chords.tonic, PitchClass::C);
}

/// The reland window (ADR 0083): the runner adopts the playing slot again
/// (stopped: at once), then a NOTE edit lands in the slot and `live`
/// before the UI lands the reland. Landing re-sends every ring, so the
/// runner plays the edit too.
#[test]
fn an_edit_in_the_reland_window_reaches_the_runner() {
    let mut rig = OrbitRig::new();
    rig.run(2);
    let yes = Confirmed::<SceneSlot>::unasked(rig.project.orbit(), S[0]);
    rig.song().reload_scene(yes).expect("nothing queued");
    rig.ui.issue_scene(rig.project.orbit());
    rig.card_read(1);
    assert_eq!(rig.view().cue, None, "the runner adopted it");
    assert_eq!(
        rig.project.orbit().queued(),
        Some(S[0]),
        "the UI has not landed it"
    );
    let mut ring = RingIdx::ALL[1];
    OrbitCell::Note.turn(1, false, rig.project.orbit_mut(), &mut rig.ui, &mut ring);
    let pool = rig.project.orbit().live().rings[1].ring.pool;
    assert_eq!(rig.project.orbit().scene(S[0]).rings[1].ring.pool, pool);
    rig.run(4);
    assert_eq!(rig.project.orbit().queued(), None, "landed");
    assert_eq!(rig.project.orbit().live().rings[1].ring.pool, pool);
    assert_eq!(rig.view().rings[1].pool, pool, "the runner plays the edit");
}

/// Each note edit reaches the playing slot as `live` takes it: NOTE,
/// CUSTOM, CLEAR up and down, a capture (the cells' and `sync`'s own
/// paths), and OCTAVE turned on VOICE.
#[test]
fn every_note_edit_reaches_the_slot() {
    use chimera_core::orbit::runner::{Capture, Captured};
    use chimera_core::project::Project;
    use chimera_core::ui::orbit::OrbitUi;
    type Case = (&'static str, fn(&mut Project, &mut OrbitUi));
    let cases: [Case; 5] = [
        ("NOTE", |p, ui| {
            let mut ring = RingIdx::ALL[1];
            OrbitCell::Note.turn(3, false, p.orbit_mut(), ui, &mut ring);
        }),
        ("CUSTOM", |p, ui| {
            ui.cursor = 1;
            let mut ring = RingIdx::ALL[1];
            OrbitCell::Set.turn(1, false, p.orbit_mut(), ui, &mut ring);
        }),
        ("CLEAR up", |p, ui| {
            let mut ring = RingIdx::ALL[1];
            OrbitCell::Clear.turn(1, true, p.orbit_mut(), ui, &mut ring);
        }),
        ("CLEAR down", |p, ui| {
            let mut ring = RingIdx::ALL[1];
            OrbitCell::Clear.turn(-1, true, p.orbit_mut(), ui, &mut ring);
        }),
        ("capture", |p, ui| {
            let mut notes = [Note::new(0).unwrap(); 8];
            for (i, n) in [50u8, 55, 62].into_iter().enumerate() {
                notes[i] = Note::new(n).unwrap();
            }
            let v = OrbitView {
                captured: Captured {
                    count: 1,
                    target: Capture::Ring(RingIdx::ALL[1]),
                    scene: chimera_core::orbit::scene::SceneIdx::ALL[0],
                    notes,
                    len: 3,
                },
                acked: ui.log().head(),
                ..OrbitView::default()
            };
            ui.sync(&v, p);
        }),
    ];
    for (name, edit) in cases {
        let (mut p, _) = Project::boxed();
        let mut ui = OrbitUi::new();
        edit(&mut p, &mut ui);
        let song = p.orbit();
        assert_ne!(*song.live(), Scene::init(), "{name}: an edit");
        assert_eq!(*song.live(), *song.scene(S[0]), "{name}: in the slot");
    }

    // OCTAVE on VOICE, through the page's encoder.
    let mut ui = in_orbit();
    feed(&mut ui, Input::press(Plus)); // RHYTHM
    tap(&mut ui, Edit); // VOICE
    assert_eq!(ui.page_def().id, chimera_core::ui::orbit::ORBIT_VOICE.id);
    feed(&mut ui, Input::turn(chimera_hal::EncoderId::D, 1));
    let song = ui.project().orbit();
    assert_ne!(
        song.live().rings[0],
        Scene::init().rings[0],
        "OCTAVE: an edit"
    );
    assert_eq!(*song.live(), *song.scene(S[0]), "OCTAVE: in the slot");
}

/// A capture the runner finishes in scene 2, before the UI has landed the
/// switch, goes into scene 2, where it was played: its slot, then `live`
/// as it lands, and the runner plays it. Scene 1 is untouched.
#[test]
fn a_capture_across_a_switch_goes_to_the_scene_it_was_played_in() {
    use chimera_core::orbit::channel::ArmTarget;
    let mut rig = OrbitRig::new();
    rig.play(true);
    rig.run_loops(1);
    let one = *rig.project.orbit().scene(S[0]);
    rig.ui.queue(S[1], rig.project.orbit_mut());
    rig.ui.arm(Some(ArmTarget::Ring(RingIdx::ALL[1])));
    rig.block();
    while rig.view().playing != S[1] {
        rig.card_read(1);
    }
    for n in [50, 55, 62] {
        rig.key(0, n, true);
    }
    rig.card_read(1);
    for n in [50, 55, 62] {
        rig.key(0, n, false);
    }
    rig.card_read(1);
    assert_eq!(rig.project.orbit().current(), S[0], "not landed yet");
    rig.run(4);
    let want = [50, 55, 62].map(|n| Note::new(n).unwrap());
    let song = rig.project.orbit();
    assert_eq!(song.current(), S[1]);
    assert_eq!(song.scene(S[1]).rings[1].ring.pool.notes(), want);
    assert_eq!(song.live().rings[1].ring.pool.notes(), want);
    assert_eq!(*song.scene(S[0]), one, "scene 1 untouched");
    assert_eq!(
        rig.view().rings[1].pool.notes(),
        want,
        "the runner plays it"
    );
}

/// A CLEAR or RELOAD waiting on the loop survives SCENE turned away and
/// back: the reland stays queued, so `live` and the slot meet again.
#[test]
fn turning_back_keeps_a_pending_reland() {
    use chimera_core::orbit::scene::OrbitSong;
    for clear in [false, true] {
        let mut song = OrbitSong::NEW;
        // A drift's stand-in: `live` off its slot.
        song.live_mut_for_test().rings[0].ring.mute = true;
        let yes = Confirmed::<SceneSlot>::unasked(&song, S[0]);
        if clear {
            song.clear_scene(yes)
        } else {
            song.reload_scene(yes)
        }
        .expect("nothing queued");
        song.queue(S[1]);
        song.queue(S[0]);
        assert_eq!(song.queued(), Some(S[0]), "clear {clear}: still due");
    }
}

/// ACCENT marks no RHYTHM: the runner's knob copy lays the kept hits'
/// accents again itself, and plays the new ACCENT.
#[test]
fn accent_alone_reaches_the_runner() {
    let mut rig = OrbitRig::new();
    rig.play(true);
    rig.run_loops(1);
    rig.song()
        .edit(&mut |s| s.rings[1].set(SceneRing::ACCENT, 2.0));
    rig.run(4);
    let w = rig.working().rings[1].ring;
    assert_eq!(w.accent(), 2);
    assert_eq!(w, w.with_accent(2), "the accents laid over the hits");
}

/// TARGET reaches the runner with no edit mask: a knob.
#[test]
fn target_reaches_the_runner() {
    let mut rig = OrbitRig::new();
    rig.play(true);
    rig.run_loops(1);
    rig.song()
        .edit(&mut |s| s.rings[1].set(SceneRing::TARGET, 3.0));
    rig.run(4);
    assert_eq!(rig.working().rings[1].target.part(), PartId::ALL[3]);
}

/// An edit's touched marks are `live`'s to send: the slot it also wrote
/// keeps none, so landing it later sends nothing twice.
#[test]
fn an_edit_leaves_its_slot_untouched() {
    let mut song = chimera_core::orbit::scene::OrbitSong::NEW;
    song.edit(&mut |s| s.rings[0].set(SceneRing::STEPS, 7.0));
    assert!(!song.live().untouched());
    assert!(song.scene(S[0]).untouched());
}

/// A project's ORBIT compares as it is kept: `live` counts, apart from the
/// slots; the slots' revs don't.
#[test]
fn songs_differ_by_live_alone() {
    use chimera_core::orbit::scene::OrbitSong;
    let a = OrbitSong::NEW;
    let mut b = a;
    assert_eq!(a, b);
    b.live_mut_for_test().chords.tonic = PitchClass::E;
    assert_ne!(a, b, "live alone differs");
    let mut c = a;
    c.edit(&mut |s| s.chords.tonic = PitchClass::E);
    assert_ne!(a, c, "an edit, slot and live");
    let mut d = c;
    d.live_mut_for_test().chords.tonic = a.live().chords.tonic;
    assert_ne!(c, d, "the slot matches, live does not");
}

/// A slot's rev never comes round in a session: 65,536 writes later (a
/// 16-bit rev's wrap) a confirmation from before them still refuses.
#[test]
fn a_confirmation_does_not_hold_again_after_65536_writes() {
    let mut ui = in_orbit();
    let n = ui.project().orbit().current();
    let c = Confirmed::<SceneSlot>::unasked(ui.project().orbit(), n);
    let song = ui.project_mut().orbit_mut();
    for _ in 0..65_536 {
        song.edit(&mut |_| {});
    }
    assert!(!c.holds(song), "the rev wrapped onto the witness");
}
