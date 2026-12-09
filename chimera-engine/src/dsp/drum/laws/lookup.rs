// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Each machine's spec, names and defaults (ADR 0381): slice 1's from
//! bank 1's table, NIMBLE's spec through bank 2's door and its names and
//! defaults as closed-door data.

use super::super::types::{Knob, KnobSet, KnobValue, Machine, NimbleMachine, PadMachine};
use super::{KnobSpec, MachineSpec, SPECS, kv};

/// The machine's names, knobs, laws and defaults: a NIMBLE machine's
/// through bank 2's door (ADR 0381), `None` while it is closed. Out of
/// line: bank 1's one door call for every caller.
#[inline(never)]
pub fn spec(machine: Machine) -> Option<&'static MachineSpec> {
    match machine.nimble() {
        None => Some(slice_1(machine)),
        Some(nimble) => nimble_spec(nimble),
    }
}

/// `nimble`'s spec: bank 2's, through the door.
#[inline(always)]
fn nimble_spec(nimble: NimbleMachine) -> Option<&'static MachineSpec> {
    #[cfg(feature = "bank2")]
    {
        crate::bank2::DOOR_CELL.with(|door| door.nimble.spec(nimble))
    }
    #[cfg(not(feature = "bank2"))]
    {
        Some(crate::dsp::drum::nimble::spec(nimble))
    }
}

/// Knob `knob` of `machine`, if it has one (and, NIMBLE's, bank 2 is
/// open).
#[inline(always)]
pub fn knob_spec(machine: Machine, knob: Knob) -> Option<KnobSpec> {
    spec(machine).and_then(|laws| laws.knob(knob))
}

/// `machine` has knob `knob`: closed-door data for NIMBLE's, so a knob's
/// edit is kept with bank 2 closed.
pub const fn has_knob(machine: Machine, knob: Knob) -> bool {
    match machine.nimble() {
        Some(nimble) => nimble.has(knob),
        None => slice_1(machine).knob(knob).is_some(),
    }
}

/// Slice 1's `machine`'s spec, bank 1's.
const fn slice_1(machine: Machine) -> &'static MachineSpec {
    &SPECS[machine.index()]
}

/// `machine`'s whole name: closed-door data for NIMBLE's (ADR 0381).
const fn name_of(machine: Machine) -> &'static str {
    match machine.nimble() {
        Some(nimble) => nimble.name(),
        None => slice_1(machine).name,
    }
}

/// MACHINE's names, in `PadMachine::ALL`'s order: slice 1's, NONE (ADR
/// 0318), then NIMBLE's (`machine_names_follow_the_list` holds the order).
pub static MACHINE_NAMES: [&str; PadMachine::ALL.len()] = [
    name_of(Machine::ToneKick),
    name_of(Machine::ToneSnare),
    name_of(Machine::ToneTom),
    name_of(Machine::ToneClap),
    name_of(Machine::ToneCowbell),
    name_of(Machine::ToneCymbal),
    name_of(Machine::MetalHat),
    name_of(Machine::MetalJingle),
    name_of(Machine::BodyShaker),
    name_of(Machine::PlainSine),
    name_of(Machine::PlainNoise),
    name_of(Machine::PlainImpulse),
    PadMachine::NONE_NAME,
    name_of(Machine::NimbleBd),
    name_of(Machine::NimbleTom),
    name_of(Machine::NimbleRim),
    name_of(Machine::NimbleSd),
    name_of(Machine::NimbleHat),
    name_of(Machine::NimbleClap),
    name_of(Machine::NimbleCowbell),
];

/// The machine's whole name.
pub fn name(machine: Machine) -> &'static str {
    let at = PadMachine::Machine(machine).index();
    MACHINE_NAMES
        .get(at)
        .copied()
        .unwrap_or(PadMachine::NONE_NAME)
}

/// The machine's short name: closed-door data for NIMBLE's.
pub fn short(machine: Machine) -> &'static str {
    match machine.nimble() {
        Some(nimble) => nimble.short(),
        None => slice_1(machine).short,
    }
}

/// A knob's default, 0 where the machine has none.
const fn default_of(knob: Option<KnobSpec>) -> KnobValue {
    match knob {
        Some(spec) => spec.default,
        None => KnobValue::ZERO,
    }
}

/// `machine`'s defaults: NIMBLE's closed-door table, slice 1's specs'.
const fn defaults_of(machine: Machine) -> KnobSet {
    match machine.nimble() {
        Some(nimble) => {
            let [ka, kb, kc, kd, ke, kf, kg, kh] = nimble.defaults();
            KnobSet::new([
                kv(ka),
                kv(kb),
                kv(kc),
                kv(kd),
                kv(ke),
                kv(kf),
                kv(kg),
                kv(kh),
            ])
        }
        None => {
            let [ka, kb, kc, kd, ke, kf, kg, kh] = slice_1(machine).knobs;
            KnobSet::new([
                default_of(ka),
                default_of(kb),
                default_of(kc),
                default_of(kd),
                default_of(ke),
                default_of(kf),
                default_of(kg),
                default_of(kh),
            ])
        }
    }
}

impl KnobSet {
    /// The machine's defaults; unused knobs 0. NIMBLE's are bank 1's
    /// closed-door data (`NimbleMachine::defaults`). A row of one table at
    /// run time, so a MACHINE turn copies it.
    #[inline(never)]
    #[optimize(size)]
    pub const fn defaults(machine: Machine) -> KnobSet {
        let at = machine.index();
        let mut rest: &[KnobSet] = &DEFAULTS;
        let mut row = 0;
        while let [first, tail @ ..] = rest {
            if row == at {
                return *first;
            }
            rest = tail;
            row += 1;
        }
        KnobSet::ZERO
    }
}

/// Every machine's defaults, in `Machine::ALL`'s order.
static DEFAULTS: [KnobSet; Machine::ALL.len()] = [
    defaults_of(Machine::ToneKick),
    defaults_of(Machine::ToneSnare),
    defaults_of(Machine::ToneTom),
    defaults_of(Machine::ToneClap),
    defaults_of(Machine::ToneCowbell),
    defaults_of(Machine::ToneCymbal),
    defaults_of(Machine::MetalHat),
    defaults_of(Machine::MetalJingle),
    defaults_of(Machine::BodyShaker),
    defaults_of(Machine::PlainSine),
    defaults_of(Machine::PlainNoise),
    defaults_of(Machine::PlainImpulse),
    defaults_of(Machine::NimbleBd),
    defaults_of(Machine::NimbleTom),
    defaults_of(Machine::NimbleRim),
    defaults_of(Machine::NimbleSd),
    defaults_of(Machine::NimbleHat),
    defaults_of(Machine::NimbleClap),
    defaults_of(Machine::NimbleCowbell),
];
