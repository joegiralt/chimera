// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! DRUM slice 2 (ADR 0269): a DRUM hit is billed for its kit's pads'
//! filters and mods, not its Sound's filter.
//!
//! A hit bills its pad's machine; a Part's bill, its kit's costliest
//! (private #951).
//!
//! The kits reach the audio through one global view (`KIT_VIEW`): every
//! test holds its writer for its whole run, so they play one at a time.

#[path = "../common/mod.rs"]
mod common;

use std::sync::{LazyLock, Mutex};

use chimera_core::budget::CONTROL_RESERVE;
use chimera_core::dsp::drum::sound::{
    Amount, HitKernel, KitBill, PAD_AMP_COST, PAD_ROUTED_COST, PadMods, PadRoute, PadSound,
    RouteDest, RouteId, RouteSource, kit_bill,
};
use chimera_core::dsp::drum::types::{
    KernelBill, Kit, Knob, KnobValue, Machine, PadId, PadMachine, Ticking, Tonal,
};
use chimera_core::dsp::drum::view::{KIT_VIEW, KitWriter};
use chimera_core::dsp::filter::FilterKind;
use chimera_core::dsp::fx_bus::FxBus;
use chimera_core::dsp::lpg::{self, LPG_COST};
use chimera_core::dsp::tape_engine::params::Retrig;
use chimera_core::dsp::voice::Voice;
use chimera_core::hw::{BlockBudget, CPU_HZ_REV_V, Cost, Cycles, MAX_VOICES};
use chimera_core::modulation::ModState;
use chimera_core::params::{EngineType, ParamSnapshot};
use chimera_core::perf::load::{CycleCounter, LoadNet};
use chimera_core::project::PartId;
use chimera_midi::value::U7;
use common::drum::{REV_V_BUDGET, drum_hits};

mod hits;
mod load_net;
mod pads;
mod plateaus;
mod readings;
mod routes;

static WRITER: LazyLock<Mutex<KitWriter>> =
    LazyLock::new(|| Mutex::new(KitWriter::take().expect("the kit writer, once")));

fn pad(n: u8) -> PadId {
    PadId::new(n - 1).expect("pads 1–12")
}

fn drum_init() -> ParamSnapshot {
    ParamSnapshot::for_engine(EngineType::Drum)
}

fn cost(p: &ParamSnapshot) -> Cost {
    Voice::cost(p, &ModState::new())
}

/// `Kit::DEFAULT` with pad 5 on `k`.
fn pad5_on(k: FilterKind) -> Kit {
    let mut kit = Kit::DEFAULT;
    kit.pad_mut(pad(5)).sound_mut().filter_mut().set_kind(k);
    kit
}

/// A second of blocks.
const SR_BLOCKS: usize = common::SR as usize / chimera_hal::BLOCK_SIZE;

/// Every pad on TONE KICK.
fn kicks() -> Kit {
    let mut k = Kit::DEFAULT;
    for id in PadId::ALL {
        k.pad_mut(id).set_machine(Machine::ToneKick.into());
    }
    k
}

/// Part 1 (channel 1) DRUM on rev V's budget, the others on channel 16,
/// every Part playing `kit`.
fn drum_rig(w: &mut KitWriter, kit: &Kit) -> common::InstRig {
    common::drum::drum_rig(w, REV_V_BUDGET, kit, kit)
}

/// Part 1's slot booked for `key`, not dying.
fn slot_for(r: &common::InstRig, key: u8) -> Option<usize> {
    r.inst.allocator().slots().iter().position(|s| {
        s.part() == Some(PartId::ALL[0]) && !s.dying() && s.note().map(|n| n.get()) == Some(key)
    })
}

/// What Part 1's slot for `key` books.
fn booked(r: &common::InstRig, key: u8) -> Cost {
    let v = slot_for(r, key).expect("a slot for the key");
    r.inst.allocator().slots()[v].cost()
}

/// A route on a pad: `src` into `dest` at `a`, in route `i`.
fn route(s: &mut PadSound, i: usize, src: RouteSource, dest: RouteDest, a: i8) {
    let r = PadRoute::new(src, dest, Amount::new(a).unwrap());
    s.routes_mut().set(RouteId::ALL[i], r);
}

/// The MIDI key INIT DRUM's pad `p` answers to.
fn key(p: PadId) -> u8 {
    p.index() as u8
}

/// The pads sounding.
fn sounding(r: &common::InstRig) -> Vec<PadId> {
    let mut p: Vec<PadId> = drum_hits(&r.inst).map(|(_, h)| h.pad()).collect();
    p.sort_unstable();
    p
}

/// ADR 0274's bill for a reading: `ceil(1.1 × reading) − 83`.
const fn billed(read: u32) -> u32 {
    (read * 11).div_ceil(10) - 83
}

/// A knob at `v`.
fn at(v: u8) -> KnobValue {
    KnobValue::new(U7::new(v).expect("0..=127"))
}
