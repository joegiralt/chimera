// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// § 4.3: MUTATE 100 and random NOTE, STEPS and CLEAR edits, the audio
/// interrupting frames. The block that applies an edit plays it (unless a
/// boundary moved it there), and until the UI sees it applied, no drift
/// overwrites it in `live`.
#[test]
fn edits_never_lost_to_drift() {
    const STEPS: usize = 1500;
    for seed in 1..=4u32 {
        let mut ui = in_orbit();
        {
            let song = ui.project_mut().orbit_mut();
            song.bpm = Bpm::clamped(Bpm::MAX);
            song.live_mut_for_test().chords.bars = chimera_core::orbit::chords::Bars::ONE;
            for r in &mut song.live_mut_for_test().rings {
                r.set(SceneRing::MUTATE, 100.0);
            }
        }
        let mut rig = ShellRig::new(ui);
        rig.b6();
        let mut rng = Rng::new(seed);
        let mut edits: Vec<Pending> = Vec::new();
        let mut checked = 0;
        for step in 0..STEPS {
            let edited = (rng.below(3) == 0).then(|| {
                let r = rng.below(5) as usize;
                let song = rig.ui.project_mut().orbit_mut();
                let kind = rng.below(4);
                match kind {
                    0 => song.live_mut_for_test().rings[r]
                        .set(SceneRing::STEPS, rng.below(32) as f32),
                    1 => {
                        let n = Note::new(36 + rng.below(60) as u8).unwrap();
                        song.live_mut_for_test().rings[r].set_chip(0, n);
                    }
                    2 => song.live_mut_for_test().rings[r].clear(),
                    _ => song
                        .live_mut_for_test()
                        .scatter(RingIdx::ALL[r], rng.below(256) as u8),
                }
                (r, kind == 0, song.live().rings[r])
            });
            let seen = rig.views.len();
            let (first, then) = (rng.below(3) as usize, 1 + rng.below(12) as usize);
            rig.late(first, Input::default(), then);
            if let Some((ring, rhythm, want)) = edited {
                edits.retain(|e| (e.ring, e.rhythm) != (ring, rhythm));
                edits.push(Pending {
                    ring,
                    rhythm,
                    want,
                    target: rig.ui.orbit().log().head(),
                    from: seen,
                });
            }
            let live = *rig.ui.project().orbit().live();
            edits.retain(|e| {
                let acked = e.acked(&rig.views);
                // The UI read the newest view at its frame's start.
                let seen_by_ui = acked.is_some_and(|i| i < seen);
                if !seen_by_ui {
                    assert!(
                        e.holds(&live.rings[e.ring]),
                        "seed {seed} step {step}: ring {} lost its edit",
                        e.ring + 1
                    );
                }
                if let Some(i) = acked
                    && i > 0
                    && rig.views[i].loops == rig.views[i - 1].loops
                {
                    assert!(
                        e.played(&rig.views[i]),
                        "seed {seed} step {step}: ring {} applied without its edit",
                        e.ring + 1
                    );
                    checked += 1;
                }
                !seen_by_ui
            });
        }
        assert!(checked > 100, "seed {seed}: {checked} edits checked");
    }
}

/// § 4.3: random acts (LEARN, keys, NOTE edits, B6) and loads of NEW, with
/// blocks the UI never sees before a load (its card read). After each
/// load: no capture or drift from before it reaches `live`, ORBIT is
/// stopped, and once a view from the load arrives both sides are in sync
/// (nothing awaits; a knob reaches the runner).
#[test]
fn loads_void_everything_before() {
    use chimera_core::note_queue::{NoteEvent, NoteKind};
    use chimera_core::orbit::chords::Bars;
    use chimera_core::{MidiChannel, MidiNote, Velocity};
    use chimera_hal::EncoderId::{D, F};
    let key = |rig: &mut ShellRig, n: u8, on: bool| {
        rig.runner.live(NoteEvent {
            channel: MidiChannel::new(1).unwrap(),
            note: MidiNote::new(n).unwrap(),
            kind: if on {
                NoteKind::On(Velocity::DEFAULT)
            } else {
                NoteKind::Off
            },
        });
    };
    for seed in 1..=4u32 {
        let mut ui = Box::new(crate::screen::stack_ui());
        screen::to_ring(&mut ui, 2);
        tap(&mut ui, Edit);
        tap(&mut ui, Edit);
        let mut rig = ShellRig::new(ui);
        let mut rng = Rng::new(seed);
        for round in 0..12u32 {
            {
                let song = rig.ui.project_mut().orbit_mut();
                song.bpm = Bpm::clamped(Bpm::MAX);
                song.live_mut_for_test().chords.bars = Bars::ONE;
                for r in &mut song.live_mut_for_test().rings {
                    r.set(SceneRing::MUTATE, 100.0);
                }
            }
            if !rig.view().running {
                rig.b6();
            }
            let mut held = Vec::new();
            for _ in 0..rng.below(60) {
                let blocks = some_blocks(&mut rng);
                match rng.below(6) {
                    0 => rig.frame(Input::turn(D, 1), blocks),
                    1 => rig.frame(Input::turn(F, 1 + rng.below(3) as i8), blocks),
                    2 => {
                        let n = 48 + rng.below(24) as u8;
                        key(&mut rig, n, true);
                        held.push(n);
                        rig.idle(blocks);
                    }
                    3 => {
                        for n in held.drain(..) {
                            key(&mut rig, n, false);
                        }
                        rig.idle(blocks);
                    }
                    _ => rig.idle(blocks),
                }
            }
            // The card read: blocks the UI doesn't see, keys ending in it.
            rig.blocks(rng.below(700) as usize);
            if rng.below(2) == 0 {
                for n in held.drain(..) {
                    key(&mut rig, n, false);
                }
                rig.blocks(rng.below(4) as usize);
            }
            rig.load_new();
            for n in held.drain(..) {
                key(&mut rig, n, false);
            }
            let new = Scene::init();
            let views = rig.views.len();
            for _ in 0..2 + rng.below(20) {
                rig.late(
                    some_blocks(&mut rng),
                    Input::default(),
                    some_blocks(&mut rng),
                );
                assert_eq!(
                    *rig.ui.project().orbit().live(),
                    new,
                    "seed {seed} round {round}: nothing from before the load"
                );
                // Once the runner has taken the load: one load a round.
                let v = rig.view();
                if v.epoch == round + 1 {
                    assert!(!v.running, "seed {seed} round {round}: stopped");
                }
            }
            while rig.views.len() == views {
                rig.idle(1);
            }
            rig.idle(1);
            assert_eq!(rig.ui.orbit().awaiting(), None, "seed {seed} round {round}");
            assert!(rig.ui.orbit().idle(), "seed {seed} round {round}");
            assert_eq!(
                drift(&rig.view()),
                scene_drift(&new),
                "seed {seed} round {round}"
            );
            rig.ui
                .project_mut()
                .orbit_mut()
                .live_mut_for_test()
                .chords
                .tonic = PitchClass::E;
            rig.idle(1);
            rig.idle(1);
            let v = rig.view();
            let chords = rig.ui.project().orbit().live().chords;
            assert_eq!(
                v.chord,
                harmony(&chords, v.seg as usize).chord,
                "seed {seed} round {round}: a knob reaches the runner"
            );
        }
    }
}
