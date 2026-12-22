// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A held note's MODE change restarts the model, billed as a glide
//! (ADR 0400, private #835).

use super::*;
use chimera_core::hw::{CPU_HZ_REV_V, SampleBudget};
use chimera_core::instrument::AudioShared;

/// Each sounding voice's glide after a block of `shared`.
fn glides(rig: &mut common::InstRig, shared: &AudioShared) -> Vec<Cost> {
    rig.block(shared);
    let slots = rig.inst.allocator().slots();
    slots
        .iter()
        .filter(|slot| !slot.is_free())
        .map(|slot| slot.glide())
        .collect()
}

fn modal_rig(held: bool) -> common::InstRig {
    let mut rig = common::InstRig::with_budget(SampleBudget::for_cpu(CPU_HZ_REV_V));
    *rig.shared.parts[0].params = common::init_params(EngineType::Modal);
    rig.shared.parts[0]
        .params
        .modal_mut()
        .expect("a MODAL Sound")
        .mode = ResonatorMode::String;
    rig.note_on(0, 60);
    rig.render(2);
    if !held {
        rig.note_off(0, 60);
        rig.render(1);
    }
    rig
}

#[test]
fn a_held_mode_change_bills_the_restart() {
    for to in [
        ResonatorMode::Modal,
        ResonatorMode::Bowed,
        ResonatorMode::Sympathetic,
    ] {
        let mut rig = modal_rig(true);
        let shared = rig.shared.clone();
        assert_eq!(glides(&mut rig, &shared), [Cost::ZERO], "before");
        let mut switched = rig.shared.clone();
        switched.parts[0]
            .params
            .modal_mut()
            .expect("a MODAL Sound")
            .mode = to;
        assert_eq!(
            glides(&mut rig, &switched),
            [ModalEngine::RESTART],
            "{to:?}"
        );
    }
}

#[test]
fn a_released_or_unchanged_note_bills_none() {
    let mut rig = modal_rig(false);
    let mut switched = rig.shared.clone();
    switched.parts[0]
        .params
        .modal_mut()
        .expect("a MODAL Sound")
        .mode = ResonatorMode::Modal;
    assert!(
        glides(&mut rig, &switched)
            .iter()
            .all(|&glide| glide == Cost::ZERO)
    );
    let mut rig = modal_rig(true);
    let mut moved = rig.shared.clone();
    moved.parts[0]
        .params
        .modal_mut()
        .expect("a MODAL Sound")
        .damp = 0.9;
    assert_eq!(glides(&mut rig, &moved), [Cost::ZERO]);
}
