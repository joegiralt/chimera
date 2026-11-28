// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Through `UiState`, a card and the runner.

use super::screen::{Input, Rig, feed, hold, tap};
use super::*;
use chimera_core::hw::CPU_HZ_REV_V;
use chimera_core::hw::SampleBudget;
use chimera_core::instrument::{AudioShared, Instrument};
use chimera_core::orbit::runner::{OrbitRunner, OrbitView};
use chimera_core::project::{ProjectFile, ProjectStatus};
use chimera_core::ui::UiState;
use chimera_core::ui::animation::UiTick;
use chimera_core::ui::hold::HOLD_MS;
use chimera_hal::ButtonId::{B2, B6, Menu, Plus, Seq};
use chimera_hal::EncoderId::A;
use chimera_hal::testkit::MemStore;

/// The audio side: the runner in the published snapshot's epoch.
struct Audio {
    shared: Box<AudioShared>,
    inst: Box<Instrument>,
    runner: Box<OrbitRunner>,
}

impl Audio {
    fn new() -> Audio {
        let sr = core::num::NonZeroU32::new(chimera_hal::SAMPLE_RATE).unwrap();
        Audio {
            shared: Box::default(),
            inst: Box::new(Instrument::new(
                chimera_hal::SAMPLE_RATE,
                SampleBudget::for_cpu(CPU_HZ_REV_V),
            )),
            runner: Box::new(OrbitRunner::new(sr)),
        }
    }

    fn view(&self) -> OrbitView {
        self.runner.view()
    }

    /// One frame: the view in, `input` (and the card), the publish,
    /// then `blocks` blocks.
    fn frame(&mut self, rig: &mut Rig<'_>, input: Input, blocks: usize) {
        rig.ui.set_orbit_view(&self.runner.view());
        rig.feed(input);
        self.shared
            .update_from(rig.ui.project().perf(), rig.epoch());
        rig.ui.publish_orbit(&mut self.shared.orbit);
        for _ in 0..blocks {
            let _ = self.runner.block(&mut self.inst, &self.shared);
        }
    }

    fn idle(&mut self, rig: &mut Rig<'_>, blocks: usize) {
        self.frame(rig, Input::default(), blocks);
    }

    /// Frames of 16 blocks until the view has seen `n` more loops,
    /// then one with none, so the drift is absorbed.
    fn loops(&mut self, rig: &mut Rig<'_>, n: u32) {
        assert!(self.view().running);
        let to = self.view().loops + n;
        for _ in 0..100 * n {
            if self.view().loops >= to {
                break;
            }
            self.idle(rig, 16);
        }
        assert!(self.view().loops >= to, "{n} loops");
        self.idle(rig, 0);
    }

    /// MENU held: the quick save, no block between.
    fn quick_save(&mut self, rig: &mut Rig<'_>) {
        self.frame(rig, Input::press(Menu).at(0), 0);
        self.frame(rig, Input::held(Menu).at(HOLD_MS), 0);
        self.frame(rig, Input::release(Menu).at(HOLD_MS + 33), 0);
    }
}

/// A card holding NEW as ALPHA, loaded, at one bar a loop and 300 BPM
/// with every ring sounding and MUTATE 100, inside ORBIT.
fn unit(ui: &mut UiState) -> (Rig<'_>, Audio, ProjectFile) {
    let mut s = MemStore::new(1);
    let f = super::screen::put(&mut s, "ALPHA");
    let mut rig = Rig::new(ui, s);
    rig.load(f);
    let song = rig.ui.project_mut().orbit_mut();
    song.bpm = Bpm::clamped(Bpm::MAX);
    song.live_mut_for_test().chords.bars = chimera_core::orbit::chords::Bars::ONE;
    for r in &mut song.live_mut_for_test().rings {
        r.set(SceneRing::MUTATE, 100.0);
        r.set(SceneRing::MUTE, 0.0);
    }
    rig.hold(Seq);
    assert!(rig.ui.location().orbit().is_some());
    // The runner takes the load's epoch first.
    let mut audio = Audio::new();
    audio.idle(&mut rig, 2);
    audio.idle(&mut rig, 0);
    (rig, audio, f)
}

/// `f` loaded through LOAD (LOAD ANYWAY if it asks), from inside
/// ORBIT, then back into ORBIT.
fn reload(rig: &mut Rig<'_>, audio: &mut Audio, f: ProjectFile) {
    rig.tap(Menu);
    rig.to(&["PROJECT", "LOAD PROJECT"]);
    let l = rig.ui.listing();
    let i = (0..l.len())
        .find(|&i| l.entry(i).unwrap().file() == f)
        .expect("listed");
    rig.bar_to(i);
    rig.tap(chimera_hal::ButtonId::Edit);
    if rig.ui.prompt_open() {
        rig.feed(Input::turn(A, -9));
        rig.feed(Input::turn(A, 1));
        rig.tap(chimera_hal::ButtonId::Edit);
    }
    assert_eq!(rig.ui.project().meta().file(), Some(f));
    while rig.ui.in_settings() {
        rig.tap(Menu);
    }
    rig.hold(Seq);
    audio.idle(rig, 2);
    audio.idle(rig, 0);
}

fn view_drift(v: &OrbitView) -> Vec<(u32, Vec<u8>, Vec<u8>)> {
    v.rings
        .iter()
        .map(|r| {
            (
                r.hits.bits(),
                r.pool.notes().iter().map(|n| n.get()).collect(),
                r.notes.iter().map(|n| n.get()).collect(),
            )
        })
        .collect()
}

/// 20 loops of drift, MENU hold, LOAD: `live` comes back as the
/// runner was playing it, and ORBIT stopped.
#[test]
fn project_save_keeps_the_drift() {
    let mut ui = Box::new(UiState::new());
    let (mut rig, mut audio, f) = unit(&mut ui);
    audio.frame(&mut rig, Input::press(B6), 1);
    audio.frame(&mut rig, Input::release(B6), 1);
    assert!(audio.view().running);
    audio.loops(&mut rig, 20);
    let playing = view_drift(&audio.view());
    assert_eq!(scene_drift(rig.ui.project().orbit().live()), playing);
    audio.quick_save(&mut rig);
    assert_eq!(rig.ui.project_status(), ProjectStatus::Saved);

    // Played on, then loaded back.
    audio.loops(&mut rig, 2);
    assert_ne!(view_drift(&audio.view()), playing);
    rig.ui.update(UiTick::for_test());
    assert_eq!(
        rig.ui.project_status(),
        ProjectStatus::Modified,
        "drift absorbed"
    );
    reload(&mut rig, &mut audio, f);
    assert_eq!(scene_drift(rig.ui.project().orbit().live()), playing);
    assert!(!audio.view().running, "a load stops ORBIT");
    assert_eq!(view_drift(&audio.view()), playing, "the runner took it");
    audio.frame(&mut rig, Input::press(B6), 1);
    audio.frame(&mut rig, Input::release(B6), 1);
    assert!(audio.view().running, "one B6 starts it again");
}

/// Review Focus 7: MENU hold while a switch to scene 3 waits saves it
/// landed: scene 3 playing, `live` its copy.
#[test]
fn quick_save_while_queued_saves_the_landing() {
    let mut ui = Box::new(UiState::new());
    let (mut rig, mut audio, f) = unit(&mut ui);
    let mut three = *rig.ui.project().orbit().live();
    three.chords.tonic = PitchClass::E;
    let song = rig.ui.project_mut().orbit_mut();
    let was = *song.live();
    *song.live_mut_for_test() = three;
    let c = Confirmed::<SceneSlot>::unasked(song, S[2]);
    song.overwrite_scene(c).unwrap();
    *song.live_mut_for_test() = was;
    audio.frame(&mut rig, Input::press(B6), 1);
    audio.frame(&mut rig, Input::release(B6), 1);
    audio.loops(&mut rig, 1);
    // SCN, SCENE → 3.
    for _ in 0..3 {
        audio.frame(&mut rig, Input::press(Plus), 0);
    }
    audio.frame(&mut rig, Input::turn(A, 2), 1);
    assert_eq!(rig.ui.project().orbit().queued(), Some(S[2]));
    assert_eq!(audio.view().cue, Some(S[2]), "waits for the loop");
    audio.quick_save(&mut rig);
    assert_eq!(rig.ui.project().orbit().queued(), Some(S[2]));
    assert_eq!(rig.ui.project().orbit().current(), S[0]);

    reload(&mut rig, &mut audio, f);
    let o = rig.ui.project().orbit();
    assert_eq!((o.current(), o.queued()), (S[2], None));
    assert_eq!(*o.live(), three);
    assert_eq!(audio.view().playing, S[2]);
}

/// ADR 0077 after a load: with a switch waiting before it, and the
/// file playing another scene than the runner was, the knobs reach
/// the runner again at once.
#[test]
fn knobs_reach_the_runner_after_a_load() {
    let mut ui = Box::new(UiState::new());
    let (mut rig, mut audio, f) = unit(&mut ui);
    // The file: scene 3 playing, in A minor.
    {
        let song = rig.ui.project_mut().orbit_mut();
        let c = Confirmed::<SceneSlot>::unasked(song, S[2]);
        song.overwrite_scene(c).unwrap();
        song.queue(S[2]);
    }
    audio.quick_save(&mut rig);
    rig.ui.project_mut().orbit_mut().queue(S[0]);
    // Playing scene 1 with a switch to scene 2 waiting.
    audio.frame(&mut rig, Input::press(B6), 1);
    audio.frame(&mut rig, Input::release(B6), 1);
    audio.loops(&mut rig, 1);
    for _ in 0..3 {
        audio.frame(&mut rig, Input::press(Plus), 0);
    }
    audio.frame(&mut rig, Input::turn(A, 1), 1);
    assert_eq!(audio.view().cue, Some(S[1]));
    assert_eq!(audio.view().playing, S[0]);

    reload(&mut rig, &mut audio, f);
    assert_eq!(audio.view().playing, S[2]);
    assert_eq!(rig.ui.project().orbit().queued(), None);
    assert_eq!(audio.view().chord.root(), PitchClass::A);
    rig.ui
        .project_mut()
        .orbit_mut()
        .live_mut_for_test()
        .chords
        .tonic = PitchClass::E;
    audio.idle(&mut rig, 1);
    assert_eq!(audio.view().chord.root(), PitchClass::E, "KEY reached it");
}

/// Boot on a file playing scene 3: the runner, which starts on slot 1,
/// is told by the first publish, before any input.
#[test]
fn boot_tells_the_runner_the_playing_scene() {
    let mut ui = Box::new(UiState::new());
    let (mut rig, _, f) = unit(&mut ui);
    {
        let song = rig.ui.project_mut().orbit_mut();
        let c = Confirmed::<SceneSlot>::unasked(song, S[2]);
        song.overwrite_scene(c).unwrap();
        song.queue(S[2]);
    }
    let mut audio = Audio::new();
    audio.quick_save(&mut rig);
    let mut boot = Box::new(UiState::new());
    let mut card = chimera_core::storage::Card::new();
    boot.boot_project(&mut card, &mut rig.s, Some(f.id()));
    assert_eq!(boot.project().orbit().current(), S[2]);
    let mut a = Audio::new();
    a.shared.update_from(boot.project().perf(), 0);
    boot.publish_orbit(&mut a.shared.orbit);
    let _ = a.runner.block(&mut a.inst, &a.shared);
    assert_eq!(a.view().playing, S[2]);
}

/// R9: STEPS turned on RING marks the project; a transport toggle doesn't. A
/// fresh NEW, ORBIT records and all, is `Pristine`.
#[test]
fn orbit_edits_mark_the_project() {
    use chimera_core::orbit::channel::{Seq as LogSeq, receive};
    let mut ui = Box::new(UiState::new());
    assert_eq!(ui.project_status(), ProjectStatus::Pristine);
    hold(&mut ui, Seq);
    tap(&mut ui, B6);
    ui.update(UiTick::for_test());
    let sent = receive(ui.orbit().log(), &mut LogSeq::default());
    assert!(sent.flip, "one TogglePlay");
    assert_eq!(ui.project_status(), ProjectStatus::Pristine, "B6");
    tap(&mut ui, B6);
    ui.update(UiTick::for_test());
    assert_eq!(ui.project_status(), ProjectStatus::Pristine, "B6 again");

    // RING 2's RHYTHM: encoder A is STEPS, 8 → 7.
    tap(&mut ui, B2);
    feed(&mut ui, Input::turn(A, -1));
    let steps = ui.project().orbit().live().rings[1].ring.fill().steps();
    assert_eq!(steps.get(), 7, "the turn reached STEPS");
    ui.update(UiTick::for_test());
    assert_eq!(ui.project_status(), ProjectStatus::Modified, "STEPS");
}
