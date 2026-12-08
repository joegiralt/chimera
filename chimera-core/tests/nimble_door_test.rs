// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE behind bank 2's door (ADR 0381), under `bank2` on a host. Closed,
//! a kit of NIMBLE pads loads and saves byte for byte and shows its
//! machines' names (bank 1's closed-door data), a NIMBLE strike is silent
//! and finished at once, and a hit ringing when the door closes ends;
//! open, it plays. The door is a process-wide static: the tests share it.
#![cfg(all(feature = "bank2", feature = "test-support"))]

mod common;

use chimera_core::Velocity;
use chimera_core::bank2::DOOR_CELL;
use chimera_core::dsp::drum::kernel::KernelState;
use chimera_core::dsp::drum::laws::{knob_spec, name, resolve};
use chimera_core::dsp::drum::types::{
    HitSeed, Kit, Knob, KnobSet, Machine, NimbleMachine, PadId, PadMachine, SampleRate,
};
use chimera_core::hw::BLOCK_SIZE;
use chimera_core::project::{PartId, Project};
use common::project::{decode, encode};

/// The door is the process's one: a test holds it for its whole run.
static DOOR: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn strike(machine: Machine) -> KernelState {
    KernelState::strike(
        resolve(machine, &KnobSet::defaults(machine)),
        Velocity::MAX,
        HitSeed::new(3),
        SampleRate::HW,
    )
}

fn block(kernel: &mut KernelState) -> [f32; BLOCK_SIZE] {
    let mut out = [0.0; BLOCK_SIZE];
    kernel.render(&mut out);
    out
}

/// Closed: a kit of NIMBLE pads loads and saves byte for byte, names its
/// machines and their cells, and keeps their defaults; their knobs show
/// nothing (bank 2's specs).
#[test]
fn closed_a_nimble_kit_loads_saves_and_shows() {
    let _door = DOOR.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    DOOR_CELL.open_host();
    let open_defaults: Vec<KnobSet> = NimbleMachine::ALL
        .iter()
        .map(|nimble| KnobSet::defaults(nimble.machine()))
        .collect();
    DOOR_CELL.close();
    let (mut project, _) = Project::boxed();
    *project.kit_mut(PartId::ALL[1]) = Kit::nimble();
    let bytes = encode(&project);
    let (mut loaded, _) = Project::boxed();
    decode(&bytes, &mut loaded).expect("a NIMBLE kit loads closed");
    assert_eq!(loaded.kit(PartId::ALL[1]), &Kit::nimble());
    assert_eq!(encode(&loaded), bytes, "saved byte for byte");
    assert_eq!(name(Machine::NimbleBd), "NIMBLE BD");
    assert_eq!(
        chimera_core::ui::renderer::pad_machine_cell(PadMachine::Machine(Machine::NimbleClap)),
        "CLAP"
    );
    for (nimble, open) in NimbleMachine::ALL.into_iter().zip(open_defaults) {
        assert_eq!(KnobSet::defaults(nimble.machine()), open, "{nimble:?}");
        assert_eq!(knob_spec(nimble.machine(), Knob::A), None, "{nimble:?}");
    }
    assert_eq!(
        loaded.kit(PartId::ALL[1]).pad(PadId::ALL[0]).machine(),
        PadMachine::Machine(Machine::NimbleBd)
    );
    DOOR_CELL.open_host();
}

/// Closed, a NIMBLE strike is silent and finished; open, it plays; and a
/// hit ringing when the door closes ends at its next block.
#[test]
fn closed_a_strike_is_silent_and_a_ringing_hit_ends() {
    let _door = DOOR.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    for nimble in NimbleMachine::ALL {
        let machine = nimble.machine();
        DOOR_CELL.close();
        let mut closed = strike(machine);
        assert!(
            block(&mut closed).iter().all(|x| *x == 0.0),
            "{nimble:?} sounds closed"
        );
        assert!(closed.finished(), "{nimble:?} rings closed");
        DOOR_CELL.open_host();
        let mut ringing = strike(machine);
        assert!(
            block(&mut ringing).iter().any(|x| x.abs() > 1e-3),
            "{nimble:?} silent open"
        );
        assert!(!ringing.finished(), "{nimble:?} ended at once");
        DOOR_CELL.close();
        assert!(
            block(&mut ringing).iter().all(|x| *x == 0.0),
            "{nimble:?} sounds closed"
        );
        assert!(
            ringing.finished(),
            "{nimble:?} rings on behind a closed door"
        );
        DOOR_CELL.open_host();
    }
}
