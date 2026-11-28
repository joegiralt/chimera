// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// NEW plays the picked take (V4, ADR 0073) as scene 1; the other seven
/// slots are neutral, and nothing waits.
#[test]
fn new_plays_v4_as_scene_1() {
    use chimera_core::orbit::scene::OrbitSong;
    let song = OrbitSong::NEW;
    assert_eq!(*song.scene(S[0]), Scene::init());
    assert_eq!(*song.live(), Scene::init());
    assert!(S[1..].iter().all(|&n| *song.scene(n) == Scene::neutral()));
    assert_eq!((song.current(), song.queued()), (S[0], None));
    let ui = crate::screen::stack_ui();
    assert_eq!(*ui.project().orbit(), song);
}

/// CLEAR on the playing slot adopted by the runner, unseen, then SCENE
/// away and back: the CLEAR stays due (ADR 0083; it used to cancel, and
/// left `live` on its old notes over a neutral slot). It lands, `live`
/// is the cleared slot, and the runner plays it.
#[test]
fn a_clear_adopted_then_turned_back_still_lands() {
    let mut rig = OrbitRig::new();
    rig.play(true);
    rig.run_loops(1);
    let yes = Confirmed::<SceneSlot>::unasked(rig.project.orbit(), S[0]);
    rig.song().clear_scene(yes).expect("nothing queued");
    rig.ui.issue_scene(rig.project.orbit());
    rig.card_read(1);
    while !(rig.view().acked == rig.ui.log().head() && rig.view().cue.is_none()) {
        rig.card_read(1);
    }
    rig.ui.queue(S[1], rig.project.orbit_mut());
    rig.ui.queue(S[0], rig.project.orbit_mut());
    let song = rig.project.orbit();
    assert_eq!(
        (song.current(), song.queued()),
        (S[0], Some(S[0])),
        "still due"
    );
    rig.run(secs(10.0));
    let song = rig.project.orbit();
    assert_eq!((song.current(), song.queued()), (S[0], None));
    assert_eq!(*song.live(), Scene::neutral(), "the cleared slot");
    assert_eq!(*song.scene(S[0]), Scene::neutral());
    assert_eq!(drift(rig.view()), scene_drift(&Scene::neutral()), "played");
}

/// `s` with `base`'s hits, notes and pools: `s` apart from its drift.
fn sans_drift(s: &Scene, base: &Scene) -> Scene {
    let mut s = *s;
    for (r, b) in s.rings.iter_mut().zip(&base.rings) {
        r.ring = r.ring.with_mask(b.ring.hits_mask()).unwrap_or(r.ring);
        r.ring.notes = b.ring.notes;
        r.ring.pool = b.ring.pool;
    }
    s
}

/// SETTINGS › ORBIT's `row` (CLEAR 1, RELOAD 3) answered yes, if it asks,
/// through the rig's frames; then back into ORBIT on ORB.
fn settings_scene_act(rig: &mut ShellRig, row: usize) {
    while rig.ui.location().orbit().is_some() {
        tap(&mut rig.ui, Menu);
    }
    screen::to_leaf(&mut rig.ui, &["ORBIT"]);
    screen::plus(&mut rig.ui, row);
    rig.tap(Edit);
    if rig.ui.prompt_open() {
        rig.frame(Input::turn(A, -9), 1);
        rig.tap(Edit);
    }
    let _ = rig.ui.step_toast(0);
    while rig.ui.in_settings() {
        tap(&mut rig.ui, Menu);
    }
    hold(&mut rig.ui, Seq);
    assert_eq!(rig.ui.page_def().id, ORBIT_ORB.id);
}

/// § 4.3: random SCENE, KEY, CLEAR, RELOAD and B6, at random
/// frame-to-block ratios and with the audio interrupting frames, every
/// edit through the page. With no drift (MUTATE 0), `live` changes only by
/// the UI's own acts; after two quiet loops the song plays what the runner
/// plays, nothing waits, the runner is in sync (a knob reaches it),
/// `live`'s rings are the runner's, and the playing slot is `live` but for
/// drift (ADR 0083).
#[test]
fn scenes_converge_after_any_interleaving() {
    const STEPS: usize = 300;
    for seed in 1..=4u32 {
        let mut ui = in_orbit();
        {
            // Slot 2: scene 1 in C, ring 1 of 8 steps, saved by SCN's
            // SAVE's own call; then scene 1's edits undone.
            let song = ui.project_mut().orbit_mut();
            song.bpm = Bpm::clamped(Bpm::MAX);
            let a = *song.live();
            song.edit(&mut |s| {
                s.chords.tonic = PitchClass::C;
                s.rings[0].set(SceneRing::STEPS, 7.0);
            });
            song.save_to(S[1]).expect("nothing queued");
            song.edit(&mut |s| *s = a);
        }
        let mut rig = ShellRig::new(ui);
        let mut rng = Rng::new(seed);
        for step in 0..STEPS {
            let (first, then) = (some_blocks(&mut rng), some_blocks(&mut rng));
            match rng.below(10) {
                0..=4 => {
                    let d = [-2, -1, 1, 2][rng.below(4) as usize];
                    // SCENE, or KEY: an edit through the page.
                    let enc = if rng.below(3) == 0 { B } else { E };
                    rig.late(first, Input::turn(enc, d), then);
                }
                5 => {
                    rig.late(first, Input::press(B6), then);
                    rig.frame(Input::release(B6), some_blocks(&mut rng));
                }
                6 => settings_scene_act(&mut rig, 1),
                7 => settings_scene_act(&mut rig, 3),
                _ => {
                    let song = rig.ui.project().orbit();
                    let (live, at) = (*song.live(), (song.current(), song.queued()));
                    rig.late(first, Input::default(), then);
                    let song = rig.ui.project().orbit();
                    if (song.current(), song.queued()) == at {
                        assert_eq!(
                            *song.live(),
                            live,
                            "seed {seed} step {step}: no act, no change"
                        );
                    }
                }
            }
        }
        // Two quiet loops, or a few frames stopped.
        if rig.view().running {
            let loops = rig.view().loops;
            while rig.view().loops < loops + 2 {
                rig.idle(25);
            }
        }
        for _ in 0..4 {
            rig.idle(1);
        }
        let v = rig.view();
        let song = rig.ui.project().orbit();
        assert_eq!(song.current(), v.playing, "seed {seed}");
        assert_eq!((song.queued(), v.cue), (None, None), "seed {seed}");
        assert_eq!(rig.ui.orbit().awaiting(), None, "seed {seed}");
        assert_eq!(scene_drift(song.live()), drift(&v), "seed {seed}");
        let slot = song.scene(song.current());
        assert_eq!(sans_drift(song.live(), slot), *slot, "seed {seed}");
        // In sync: a knob, KEY, reaches the runner.
        let d = if song.live().chords.tonic == PitchClass::B {
            -1
        } else {
            1
        };
        rig.frame(Input::turn(B, d), 1);
        rig.idle(1);
        rig.idle(1);
        let v = rig.view();
        let chords = rig.ui.project().orbit().live().chords;
        assert_eq!(
            v.chord,
            harmony(&chords, v.seg as usize).chord,
            "seed {seed}"
        );
    }
}

/// Review Focus 1: the loop boundary falls between the UI's view read and
/// its SCENE turn, so the switch waits a loop on a drift the UI has not
/// absorbed. RHYTHM and ORB draw the runner's hits all the while, never
/// the scene's bare ones.
#[test]
fn rhythm_draws_the_drift_while_a_switch_waits() {
    use chimera_core::ui::orbit::draw::OrbitFrame;
    let mut ui = in_orbit();
    for r in &mut ui.project_mut().orbit_mut().live_mut_for_test().rings {
        r.set(SceneRing::MUTATE, 100.0);
    }
    let mut rig = ShellRig::new(ui);
    rig.b6();
    rig.until(|v| v.running && v.loops >= 2);
    let at = |rig: &ShellRig| rig.views.len();
    let loops = rig.view().loops;
    rig.until(|v| v.loops != loops);
    let start = at(&rig);
    let loops = rig.view().loops;
    rig.until(|v| v.loops != loops);
    let len = at(&rig) - start;
    let start = at(&rig);
    while at(&rig) < start + len - 10 {
        rig.idle(1);
    }
    let loops = rig.view().loops;
    rig.late(20, Input::turn(E, 1), 1);
    assert_ne!(rig.view().loops, loops, "the boundary fell in the frame");
    assert_eq!(rig.ui.project().orbit().queued(), Some(S[1]));
    let loops = rig.view().loops;
    let mut drifted = false;
    while rig.view().loops == loops {
        let (song, o) = (rig.ui.project().orbit(), rig.ui.orbit());
        let f = OrbitFrame::new(song, o);
        for r in chimera_core::orbit::RingIdx::ALL {
            let seen = o.status.rings[r.get() as usize].hits;
            assert_eq!(f.hits(r), seen, "ring {} draws the drift", r.get() + 1);
            drifted |= song.live().rings[r.get() as usize].ring.hits_mask() != seen;
        }
        rig.idle(1);
    }
    assert!(drifted, "the boundary moved a hit `live` hasn't taken");
}

/// Review Focus 3: SCENE spun over seven slots and back while the runner
/// stalls, more commands than the log holds. Only the last slot lands,
/// and none between ever plays.
#[test]
fn a_scene_spin_during_a_stall_lands_only_the_last() {
    let mut rig = ShellRig::new(in_orbit());
    rig.b6();
    rig.until(|v| v.running && v.loops >= 1);
    let loops = rig.view().loops;
    rig.until(|v| v.loops != loops);
    let from = rig.views.len();
    for d in [1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1] {
        rig.frame(Input::turn(E, d), 0);
    }
    for _ in 0..8 {
        rig.idle(0);
    }
    assert_eq!(rig.ui.project().orbit().queued(), Some(S[2]));
    let loops = rig.view().loops;
    rig.until(|v| v.loops != loops);
    rig.idle(1);
    assert!(
        rig.views[from..]
            .iter()
            .all(|v| v.playing == S[0] || v.playing == S[2]),
        "no slot between plays"
    );
    let song = rig.ui.project().orbit();
    assert_eq!((song.current(), song.queued()), (S[2], None));
}

/// Review Focus 4: stopped under SYNC EXT, SCENE → 2 is published and a
/// MIDI Start reaches the block that reads it: ORBIT starts in scene 2,
/// its slot whole.
#[test]
fn a_daw_start_lands_the_waiting_switch() {
    use chimera_core::note_queue::RealTime;
    let mut rig = ShellRig::new(in_orbit());
    rig.idle(2);
    assert!(!rig.view().running);
    assert_eq!(
        rig.ui.midi().sync,
        chimera_core::orbit::clock::SyncMode::Ext
    );
    rig.frame(Input::turn(E, 1), 0);
    let now = rig.runner.now();
    rig.runner.realtime(0, RealTime::Start, now);
    rig.blocks(1);
    let v = rig.view();
    assert!(v.running, "the DAW's Start plays");
    assert_eq!(v.playing, S[1]);
    assert_eq!(drift(&v), scene_drift(&slot(&rig.ui, 1)), "slot 2 whole");
}
