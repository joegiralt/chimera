// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! ORBIT's pages as drawn and turned: RHYTHM's pattern, VOICE's bars,
//! NOTES' chips, CHRD's segments and ORB's CUSTOM circle; and the custom
//! set's record. Their screens are locked in `screen_golden_test`
//! (`orbit_rhythm`, `orbit_voice`, `orbit_notes`, `orbit_notes_step`,
//! `orbit_chrd`, `orbit_custom`).

// ORBIT's UI: SEQ hold opens it only with the feature.
#![cfg(feature = "orbit")]

#[path = "../common/mod.rs"]
mod common;
#[path = "../screen/mod.rs"]
mod screen;

use chimera_core::orbit::chords::ScaleKind;
use chimera_core::orbit::clock::step_at;
use chimera_core::orbit::scene::{Scene, decode_scale, encode_scale};
use chimera_core::ui::UiState;
use chimera_core::ui::orbit::{ORBIT_CHRD, ORBIT_CUSTOM, ORBIT_ORB, ORBIT_RHYTHM};
use chimera_core::ui::theme;
use chimera_hal::ButtonId::{Edit, Plus, Seq};
use chimera_hal::EncoderId::{A, B, C, D, E};
use chimera_theory::{Interval, Scale};
use screen::{Input, feed, hold, render, tap};

mod circle;
mod custom;
mod frames;
mod orb;
mod rings;
mod voice;

/// Ring `n`'s NOTES page (two EDITs from RHYTHM).
fn to_notes(ui: &mut UiState, n: usize) {
    screen::to_ring(ui, n);
    tap(ui, Edit);
    tap(ui, Edit);
    assert_eq!(ui.page_def().id, chimera_core::ui::orbit::ORBIT_NOTES.id);
}

/// What `act` sent the runner, folded as it applies it: read from the
/// log, and then acked as a view would, so the log never fills.
fn sent(ui: &mut UiState, act: impl FnOnce(&mut UiState)) -> chimera_core::orbit::channel::Batch {
    use chimera_core::orbit::channel::receive;
    use chimera_core::orbit::runner::OrbitView;
    let mut at = ui.orbit().log().head();
    act(ui);
    let b = receive(ui.orbit().log(), &mut at);
    ui.set_orbit_view(&OrbitView {
        acked: at,
        ..OrbitView::default()
    });
    b
}

/// The selected ring, as an index.
fn sel(ui: &UiState) -> chimera_core::orbit::RingIdx {
    ui.location().orbit().unwrap().ring()
}

/// The selected ring as the project holds it.
fn sel_ring(ui: &UiState) -> chimera_core::orbit::scene::SceneRing {
    let r = ui.location().orbit().unwrap().ring();
    ui.project().orbit().live().rings[r.get() as usize]
}
