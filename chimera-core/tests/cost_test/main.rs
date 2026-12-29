// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! CPU costs (ADR 0013): cycles/sample per voice, measured on the bench
//! (rev V at 480 MHz, 2026-09-27) and rounded up.

#[path = "../common/mod.rs"]
mod common;

use chimera_core::budget::{
    CONTROL_RESERVE, FORMANT_N, FORMANT_N_UNLINKED, HEAVY_OVERHEAD, PART_FIRST, PART_REST,
};
use chimera_core::dsp::algo::algorithms::{ALGO_COUNT, AlgoId};
use chimera_core::dsp::algo::engine::AlgoEngine;
use chimera_core::dsp::algo::kinds::{Linked, OpKind, fits};
use chimera_core::dsp::algo::params::AlgoParams;
use chimera_core::dsp::algo::plan::OPS;
use chimera_core::dsp::algo::waves::WaveId;
use chimera_core::dsp::engines::EngineSlot;
use chimera_core::dsp::filter::ladder::{LADDER_COST, LADDER_MOVE_COST};
use chimera_core::dsp::filter::sem::{SEM_COST, SEM_MOVE_COST};
use chimera_core::dsp::filter::{FilterKind, FilterMode, K2040Voice};
use chimera_core::dsp::fx_bus::FxBus;
use chimera_core::dsp::tape_engine::TapeMachine;
use chimera_core::dsp::tape_engine::Way;
use chimera_core::dsp::voice::Voice;
use chimera_core::dsp::voice_fx::params::{FxType, VoiceFxParams};
use chimera_core::hw::{
    CPU_HZ_REV_V, CPU_HZ_REV_Y, Cost, FLOOR_VOICES, FLOOR_VOICES_FORMANT, MAX_VOICES, SampleBudget,
};
use chimera_core::instrument::{AudioShared, NoteOrigin};
use chimera_core::modulation::{FixedCol, MAX_MOD_SOURCES, ModRouting, ModSource, ModState, VCA};
use chimera_core::params::{EngineType, ParamSnapshot};
use chimera_core::project::PartId;
use chimera_core::taps::TapOp;

mod filter_bills;
mod formant;
mod kind_bills;
mod modal;
mod model;
mod routing;
mod steals;
mod tape;
mod va;
mod voice_counts;

const UNROUTED: [bool; OPS] = [false; OPS];

/// Bills with every stage run, as with bank 2 closed: the terms these
/// tests sum. The credits (ADR 0404) are `credit_test`'s; nothing in this
/// binary takes the switch back.
fn whole_bills() {
    use chimera_core::dsp::skips::{Skip, force};
    force(&[Skip::Credits]);
}

fn cost(p: &AlgoParams) -> u32 {
    AlgoEngine::cost(p, &UNROUTED).0
}

fn voice_cost(e: EngineType) -> Cost {
    Voice::cost(&ParamSnapshot::for_engine(e), &ModState::new())
}

/// The bench's worst case: A14 and A22 mid-MORPH, six operators, all with
/// feedback.
fn worst() -> AlgoParams {
    let mut p = AlgoParams::default();
    p.try_set_algs(AlgoId::A14, AlgoId::A22).unwrap();
    p.morph = 64;
    for op in p.ops.iter_mut() {
        (op.level, op.feedback) = (99, chimera_core::dsp::algo::params::Fdbk::tx(7));
    }
    p
}

/// The Modal Sound, STRING at BODY 0.3: `COST_STRING` 305 and `BODY` 70
/// (the 0.4 unit at 12 voices, ADR 0343), plus
/// `CHAIN_COST` (30 since ADR 0060, 36 with ADR 0110's amp gate). Algo is priced from its patch.
/// Each engine's default filter bills over the LP24 its term carries (VA's
/// 2040 REV2, 15).
#[test]
fn voice_costs_are_the_billed_literals() {
    whole_bills();
    assert_eq!(Voice::CHAIN_COST, Cost(36));
    assert_eq!(
        voice_cost(EngineType::Modal),
        Cost(411) + chimera_core::dsp::modal::ModalEngine::PITCH + ModRouting::BASE + LP24
    );
    let mods = ModState::new();
    for e in EngineType::ALL {
        let p = ParamSnapshot::for_engine(e);
        assert_eq!(
            Voice::cost(&p, &mods),
            EngineSlot::cost(&p, &mods)
                + Voice::CHAIN_COST
                + p.filter.filter_cost()
                + ModRouting::BASE,
            "{e:?}"
        );
    }
}

/// The SVF at LP24, the default: the engine terms already carry it.
const LP24: Cost = FilterKind::Svf.cost(K2040Voice::Rev2);

/// A snapshot on `kind` (its default mode), ALGO.
fn on(kind: FilterKind) -> ParamSnapshot {
    let mut p = ParamSnapshot::for_engine(EngineType::Algo);
    p.filter.set_kind(kind);
    p
}

/// LFO 1 into the FREQ column at `amount`.
fn cutoff_lfo(amount: i8) -> ModState {
    let mut ms = ModState::with_sources(8);
    ms.set_fixed(ModSource::Lfo1.index(), FixedCol::Freq, amount);
    ms
}

fn routed(routes: &[ModSource]) -> ModState {
    let mut ms = ModState::with_sources(MAX_MOD_SOURCES);
    for s in routes {
        assert!(ms.set_route_addr(s.index(), VCA, 127));
    }
    ms
}

/// The patch the model prices highest: all six operators with feedback on
/// the algorithm pair whose union has the most links.
fn costliest() -> AlgoParams {
    let mut p = worst();
    let mut best = (0, p);
    for a in 0..32u8 {
        for b in 0..32u8 {
            p.try_set_algs(AlgoId::clamped(a), AlgoId::clamped(b))
                .unwrap();
            if cost(&p) > best.0 {
                best = (cost(&p), p);
            }
        }
    }
    best.1
}

fn voices_at(cpu_hz: u32, p: &AlgoParams) -> u32 {
    let budget = SampleBudget::for_cpu(cpu_hz).as_cost().0;
    let voice = Voice::CHAIN_COST.0 + ModRouting::BASE.0 + LP24.0 + cost(p);
    ((budget - FxBus::COST.0 - PART_FIRST.0) / voice).min(MAX_VOICES as u32)
}

/// A16 ∪ A17 at MORPH 64, six operators with feedback: 12 links, ADR
/// 0026's costliest shape.
fn a16_a17() -> AlgoParams {
    let mut p = worst();
    p.try_set_algs(AlgoId::A16, AlgoId::A17).unwrap();
    p
}

/// The master tape is on the chain (ADR 0055): the bus costs more, and
/// some counts below are one fewer.
const TAPE: bool = cfg!(feature = "master-tape");

/// A16 ∪ A17 as the bench plays it: the costliest voice (909).
fn a16_a17_sound() -> ParamSnapshot {
    let mut p = ParamSnapshot::for_engine(EngineType::Algo);
    *p.algo_mut().expect("an ALGO Sound") = a16_a17();
    p
}

/// The room the admission tables plan for: the bus without the master
/// tape (1,190), the knobs' 14 (ADR 0116), the LFO clocks' 10 (ADR 0135)
/// and a note-on burst (859, ADR 0091), 2,073; with the master tape's bus
/// (1,494), 2,377. Admission books the burst only while ORBIT plays
/// (`Instrument::reserved`), so the columns without ORBIT keep a burst's
/// margin, and the ORBIT column, its block (171) on top, is admission's
/// room exactly. Spec § 5's admission table is counted against it (private #836).
/// What admission holds beside one Part's voices: the bus, the control
/// reserve, ORBIT's burst and the Part's first voice (ADR 0343).
fn reserved() -> u32 {
    (FxBus::COST_NO_TAPE
        + CONTROL_RESERVE
        + chimera_core::instrument::Instrument::BURST
        + PART_FIRST)
        .0
}
fn reserved_tape() -> u32 {
    (FxBus::COST_TAPE + CONTROL_RESERVE + chimera_core::instrument::Instrument::BURST + PART_FIRST)
        .0
}
fn orbit_cost() -> u32 {
    chimera_core::orbit::runner::OrbitRunner::COST.0
}

/// A matrix with `routes` (source, destination, amount) and nothing else;
/// `None` if a destination takes no route.
fn try_routes(routes: &[(ModSource, chimera_core::addr::ParamAddr, i8)]) -> Option<ModState> {
    let mut ms = ModState::from_registry(&chimera_core::mod_path::ModDestRegistry::new(), 8);
    for &(s, addr, amt) in routes {
        let d = ms.find(addr).or_else(|| ms.push(addr))?;
        ms.set_route(s.index(), d, amt);
    }
    Some(ms)
}

fn routes(r: &[(ModSource, chimera_core::addr::ParamAddr, i8)]) -> ModState {
    try_routes(r).expect("every destination modulatable")
}

fn tape_sound(model: chimera_core::dsp::tape_engine::TapeModel) -> ParamSnapshot {
    let mut p = ParamSnapshot::for_engine(EngineType::Tape);
    p.tape_mut().expect("a TAPE Sound").machine = TapeMachine::of(model);
    p
}

/// Recost's reach on a Sound with a FRMT (ADR 0131): its Part's term
/// and its voices' each.
fn reach(p: &AlgoParams) -> (u32, u32) {
    use chimera_core::dsp::voice::HighNote;
    if p.kinds().all().contains(&OpKind::Formant) {
        (HighNote::PART_COST.0, HighNote::VOICE_COST.0)
    } else {
        (0, 0)
    }
}

/// Voices of `p` beside `bus` with `extra` over its engine each, and its
/// formant reach.
fn voices_beside(p: &AlgoParams, bus: Cost, extra: u32) -> u32 {
    let (part, voice) = reach(p);
    (SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0
        - bus.0
        - CONTROL_RESERVE.0
        - part
        - PART_FIRST.0)
        / (AlgoEngine::cost(p, &[false; OPS]).0 + extra + voice)
}

/// Voices of `p` at the heavy routing, with the tape and without.
fn voices(p: &AlgoParams) -> (u32, u32) {
    let v = |bus: Cost| voices_beside(p, bus, HEAVY_OVERHEAD.0);
    (v(FxBus::COST_TAPE), v(FxBus::COST_NO_TAPE))
}
