// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A held note's MODE change restarts the model, billed as a glide
//! (ADR 0400, private #835).

use super::*;
use chimera_core::hw::{CPU_HZ_REV_V, SampleBudget};
use chimera_core::instrument::AudioShared;

/// Each sounding voice's glide after a block of `shared`.
fn glides(r: &mut common::InstRig, shared: &AudioShared) -> Vec<Cost> {
    r.block(shared);
    let slots = r.inst.allocator().slots();
    slots
        .iter()
        .filter(|s| !s.is_free())
        .map(|s| s.glide())
        .collect()
}

fn rig(held: bool) -> common::InstRig {
    let mut r = common::InstRig::with_budget(SampleBudget::for_cpu(CPU_HZ_REV_V));
    *r.shared.parts[0].params = common::init_params(EngineType::Modal);
    r.shared.parts[0].params.modal.mode = ResonatorMode::String;
    r.note_on(0, 60);
    r.render(2);
    if !held {
        r.note_off(0, 60);
        r.render(1);
    }
    r
}

#[test]
fn a_held_mode_change_bills_the_restart() {
    for to in [
        ResonatorMode::Modal,
        ResonatorMode::Bowed,
        ResonatorMode::Sympathetic,
    ] {
        let mut r = rig(true);
        let shared = r.shared.clone();
        assert_eq!(glides(&mut r, &shared), [Cost::ZERO], "before");
        let mut switched = r.shared.clone();
        switched.parts[0].params.modal.mode = to;
        assert_eq!(glides(&mut r, &switched), [ModalEngine::RESTART], "{to:?}");
    }
}

#[test]
fn a_released_or_unchanged_note_bills_none() {
    let mut r = rig(false);
    let mut switched = r.shared.clone();
    switched.parts[0].params.modal.mode = ResonatorMode::Modal;
    assert!(glides(&mut r, &switched).iter().all(|&g| g == Cost::ZERO));
    let mut r = rig(true);
    let mut moved = r.shared.clone();
    moved.parts[0].params.modal.damp = 0.9;
    assert_eq!(glides(&mut r, &moved), [Cost::ZERO]);
}
