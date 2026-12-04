// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Each machine's spec, names and defaults (ADR 0381): slice 1's from
//! bank 1's table, NIMBLE's spec through bank 2's door and its names and
//! defaults as closed-door data.

use super::super::types::{Knob, KnobSet, Machine, NimbleMachine, PadMachine};
use super::{KnobSpec, MachineSpec, SPECS, kv};

/// The machine's names, knobs, laws and defaults: a NIMBLE machine's
/// through bank 2's door (ADR 0381), `None` while it is closed. Out of
/// line: bank 1's one door call for every caller.
#[inline(never)]
pub fn spec(m: Machine) -> Option<&'static MachineSpec> {
    match m.nimble() {
        None => Some(slice_1(m)),
        Some(n) => nimble_spec(n),
    }
}

/// `n`'s spec: bank 2's, through the door.
#[inline(always)]
fn nimble_spec(n: NimbleMachine) -> Option<&'static MachineSpec> {
    #[cfg(feature = "bank2")]
    {
        crate::bank2::DOOR_CELL.with(|d| d.nimble.spec(n))
    }
    #[cfg(not(feature = "bank2"))]
    {
        Some(crate::dsp::drum::nimble::spec(n))
    }
}

/// Knob `k` of machine `m`, if it has one (and, NIMBLE's, bank 2 is open).
#[inline(always)]
pub fn knob_spec(m: Machine, k: Knob) -> Option<KnobSpec> {
    spec(m).and_then(|s| s.knob(k))
}

/// Machine `m` has knob `k`: closed-door data for NIMBLE's, so a knob's
/// edit is kept with bank 2 closed.
pub const fn has_knob(m: Machine, k: Knob) -> bool {
    match m.nimble() {
        Some(n) => n.has(k),
        None => slice_1(m).knob(k).is_some(),
    }
}

/// Slice 1's machine `m`'s spec, bank 1's.
const fn slice_1(m: Machine) -> &'static MachineSpec {
    &SPECS[m.index()]
}

/// MACHINE's names, in `PadMachine::ALL`'s order: slice 1's, NONE (ADR
/// 0318), then NIMBLE's, closed-door data (ADR 0381).
pub static MACHINE_NAMES: [&str; PadMachine::ALL.len()] = {
    let mut n = [PadMachine::NONE_NAME; PadMachine::ALL.len()];
    let mut i = 0;
    while i < PadMachine::ALL.len() {
        if let PadMachine::Machine(m) = PadMachine::ALL[i] {
            n[i] = match m.nimble() {
                Some(x) => x.name(),
                None => slice_1(m).name,
            };
        }
        i += 1;
    }
    n
};

/// The machine's whole name.
pub fn name(m: Machine) -> &'static str {
    let at = PadMachine::Machine(m).index();
    MACHINE_NAMES
        .get(at)
        .copied()
        .unwrap_or(PadMachine::NONE_NAME)
}

/// The machine's short name: closed-door data for NIMBLE's.
pub fn short(m: Machine) -> &'static str {
    match m.nimble() {
        Some(n) => n.short(),
        None => slice_1(m).short,
    }
}

impl KnobSet {
    /// The machine's defaults; unused knobs 0. NIMBLE's are bank 1's
    /// closed-door data (`NimbleMachine::defaults`).
    pub const fn defaults(m: Machine) -> KnobSet {
        DEFAULTS[m.index()]
    }
}

/// Every machine's defaults, in `Machine::ALL`'s order: one table, so a
/// MACHINE turn copies a row.
static DEFAULTS: [KnobSet; Machine::ALL.len()] = {
    let mut t = [KnobSet::ZERO; Machine::ALL.len()];
    let mut at = 0;
    while at < Machine::ALL.len() {
        let m = Machine::ALL[at];
        let mut i = 0;
        while i < Knob::ALL.len() {
            match m.nimble() {
                Some(n) => t[at].set(Knob::ALL[i], kv(n.defaults()[i])),
                None => {
                    if let Some(ks) = slice_1(m).knobs[i] {
                        t[at].set(Knob::ALL[i], ks.default);
                    }
                }
            }
            i += 1;
        }
        at += 1;
    }
    t
};
