// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Scenes (Task 16, spec § 4.1, § 6.3): SCN's SCENE queues one, which
//! lands on the loop; SEQ saves the playing one with its drift; SCN's SAVE
//! over another saved scene asks, and only its pill overwrites.

// ORBIT's UI: SEQ hold opens it only with the feature.
#![cfg(feature = "orbit")]

#[path = "../common/mod.rs"]
mod common;
#[path = "../screen/mod.rs"]
mod screen;

use chimera_core::block::Block;
use chimera_core::orbit::RingIdx;
use chimera_core::orbit::channel::{SceneCmd, Seq as LogSeq};
use chimera_core::orbit::chords::harmony;
use chimera_core::orbit::clock::Bpm;
use chimera_core::orbit::engine::{OrbitEvent, OrbitKind};
use chimera_core::orbit::rng::Rng;
use chimera_core::orbit::runner::OrbitView;
use chimera_core::orbit::scene::{Scene, SceneIdx, SceneRing};
use chimera_core::part::{Held, LiveSnap};
use chimera_core::project::{Confirmed, PartId, SceneSlot};
use chimera_core::ui::UiState;
use chimera_core::ui::busy::ToastStep;
use chimera_core::ui::orbit::{ORBIT_ORB, ORBIT_SCN, OrbitCell};
use chimera_core::ui::region::{RegionData, RegionKind};
use chimera_hal::ButtonId::{B2, B6, Edit, Menu, Minus, Plus, Seq};
use chimera_hal::EncoderId::{A, B, E};
use chimera_theory::{Note, PitchClass, SnapTo, snap};
use common::orbit::{OrbitRig, secs};
use screen::{Input, ShellRig, feed, hold, tap};

mod cells;
mod edits;
mod land;
mod returns;
mod save;
mod switches;

const S: [SceneIdx; 8] = SceneIdx::ALL;

/// A fresh UI, inside ORBIT on ORB.
fn in_orbit() -> Box<UiState> {
    let mut ui = Box::new(crate::screen::stack_ui());
    hold(&mut ui, Seq);
    assert!(ui.location().orbit().is_some());
    ui
}

/// ORB → RING → CHRD → SCN.
fn to_scn(ui: &mut UiState) {
    for _ in 0..3 {
        feed(ui, Input::press(Plus));
    }
    assert_eq!(ui.page_def().id, ORBIT_SCN.id);
}

/// SCN's cells, in order: SCENE, SAVE, SWITCH.
#[test]
fn scn_holds_scene_save_switch() {
    use chimera_core::ui::block_def::SlotBinding;
    let cells: Vec<_> = ORBIT_SCN
        .params
        .iter()
        .filter_map(|p| match p.binding {
            SlotBinding::Orbit(c) => Some(c),
            _ => None,
        })
        .collect();
    assert_eq!(
        cells,
        [OrbitCell::Scene, OrbitCell::Save, OrbitCell::Switch]
    );
    assert_eq!(ORBIT_SCN.id, 84);
}

fn toast(ui: &mut UiState) -> String {
    match ui.step_toast(0) {
        ToastStep::Show(l) => l.as_str().into(),
        s => panic!("no toast: {s:?}"),
    }
}

fn slot(ui: &UiState, n: usize) -> Scene {
    *ui.project().orbit().scene(S[n])
}

/// SCN's SAVE turned to slot `n` (one-based), then EDIT.
fn save_to(ui: &mut UiState, n: usize) {
    let from = ui.orbit().save_slot(ui.project().orbit()).get() as i8;
    feed(ui, Input::turn(B, n as i8 - 1 - from));
    tap(ui, Edit);
}

/// The live scene, edited so it differs from every slot.
fn edit_live(ui: &mut UiState, tonic: PitchClass) {
    ui.project_mut()
        .orbit_mut()
        .live_mut_for_test()
        .chords
        .tonic = tonic;
}

/// The question the open prompt asks.
fn question(ui: &UiState) -> String {
    ui.prompt_words_for_test()
        .map(|(q, _)| q.as_str().into())
        .unwrap_or_default()
}

/// Each ring's drift as a view shows it.
fn drift(v: &OrbitView) -> Vec<(u32, Vec<u8>, Vec<u8>)> {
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

/// Each ring's drift as a scene holds it.
fn scene_drift(s: &Scene) -> Vec<(u32, Vec<u8>, Vec<u8>)> {
    s.rings
        .iter()
        .map(|r| {
            (
                r.ring.hits_mask().bits(),
                r.ring.pool.notes().iter().map(|n| n.get()).collect(),
                r.ring.notes.iter().map(|n| n.get()).collect(),
            )
        })
        .collect()
}

/// Slot 2 as scene 1 in C, every ring MUTATE 100: written through the
/// test-only overwrite, `live` left as scene 1.
fn with_c_in_slot_2(rig: &mut OrbitRig) -> Scene {
    let a = *rig.project.orbit().live();
    let mut b = a;
    b.chords.tonic = PitchClass::C;
    for r in &mut b.rings {
        r.set(SceneRing::MUTATE, 100.0);
    }
    *rig.song().live_mut_for_test() = b;
    let c = Confirmed::<SceneSlot>::unasked(rig.project.orbit(), S[1]);
    rig.song().overwrite_scene(c).expect("nothing queued");
    *rig.song().live_mut_for_test() = a;
    b
}

/// A frame's blocks in the property tests: a few, so the runner keeps up.
fn some_blocks(rng: &mut Rng) -> usize {
    rng.below(4) as usize
}

/// The newest edit of one ring's rhythm or notes, as `live` holds it.
struct Pending {
    ring: usize,
    rhythm: bool,
    want: SceneRing,
    /// The log's head once it was flushed.
    target: LogSeq,
    /// The first view after it.
    from: usize,
}

impl Pending {
    fn holds(&self, r: &SceneRing) -> bool {
        match self.rhythm {
            true => r.ring.hits_mask() == self.want.ring.hits_mask(),
            false => r.ring.pool == self.want.ring.pool && r.ring.notes == self.want.ring.notes,
        }
    }

    fn played(&self, v: &OrbitView) -> bool {
        let r = &v.rings[self.ring];
        match self.rhythm {
            true => r.hits == self.want.ring.hits_mask(),
            false => r.pool == self.want.ring.pool && r.notes == self.want.ring.notes,
        }
    }

    /// The first view at or past its seq.
    fn acked(&self, views: &[OrbitView]) -> Option<usize> {
        (self.from..views.len()).find(|&i| views[i].acked.since(self.target) < 128)
    }
}

/// SCENE turned by `by` on ORB, playing: frames until the runner plays
/// the new scene and the song has landed it.
fn switch(rig: &mut ShellRig, by: i8) {
    let to = S[(rig.ui.project().orbit().current().get() as i8 + by) as usize];
    rig.frame(Input::turn(E, by), 1);
    rig.until(|v| v.playing == to && v.cue.is_none());
    rig.idle(1);
    let song = rig.ui.project().orbit();
    assert_eq!((song.current(), song.queued()), (to, None));
}
