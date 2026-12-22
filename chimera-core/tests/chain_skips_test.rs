// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The chain's bit-for-bit skips (ADR 0373, 0375, the fixed columns) and
//! the open top's guards (ADR 0374), each against the same notes with the
//! skip forced off: every guard that keeps a stored Sound bit for bit has
//! a case here that fails without it.

mod common;

use std::sync::{Mutex, MutexGuard};

use chimera_core::addr::{BlockRef, Op, ParamAddr};
use chimera_core::dsp::algo::params::{AlgoOpParams, AlgoParams};
use chimera_core::dsp::algo::waves::WaveId;
use chimera_core::dsp::skips::{self, Skip};
use chimera_core::hw::{CPU_HZ_REV_V, SampleBudget};
use chimera_core::modulation::{FixedCol, MAX_MOD_SOURCES, ModSource, ModState};
use chimera_core::params::{EngineType, ParamSnapshot};
use chimera_core::taps::TapOp;
use common::InstRig;

/// The switch is global: one case at a time.
static SWITCH: Mutex<()> = Mutex::new(());

fn locked() -> MutexGuard<'static, ()> {
    SWITCH.lock().unwrap_or_else(|e| e.into_inner())
}

/// ALGO's operator 1 alone on a saw, CUTOFF 2 kHz.
fn saw() -> ParamSnapshot {
    let mut params = ParamSnapshot::for_engine(EngineType::Algo);
    *params.algo_mut().expect("an ALGO Sound") = AlgoParams::single(WaveId::SAW);
    params.filter.cutoff = 2_000.0;
    params
}

fn matrix() -> ModState {
    ModState::with_sources(MAX_MOD_SOURCES)
}

/// `play` on Part 1 from rest, every DAC sample's bits, with `forced`
/// forced off.
fn played(
    params: &ParamSnapshot,
    mods: &ModState,
    forced: &[Skip],
    play: impl Fn(&mut InstRig, usize),
) -> Vec<u32> {
    skips::force(forced);
    let mut rig = InstRig::with_budget(SampleBudget::for_cpu(CPU_HZ_REV_V));
    *rig.shared.parts[0].params = params.clone();
    *rig.shared.parts[0].mod_state = mods.clone();
    rig.note_on(0, 48);
    let mut out = Vec::new();
    for round in 0..ROUNDS {
        play(&mut rig, round);
        out.extend(rig.out().iter().flatten().map(|x| x.to_bits()));
    }
    skips::force(&[]);
    out
}

/// Values a block puts out: every DAC pair's stereo samples.
fn rig_block() -> usize {
    chimera_core::hw::DAC_PAIRS * 2 * chimera_hal::BLOCK_SIZE
}

/// The same notes with `skip` taken and forced off play the same bits.
fn same(skip: Skip, params: &ParamSnapshot, mods: &ModState, play: impl Fn(&mut InstRig, usize)) {
    let _g = locked();
    let taken = played(params, mods, &[], &play);
    let forced = played(params, mods, &[skip], &play);
    assert!(taken.iter().any(|&b| b != 0), "{skip:?}: silent");
    let first = taken.iter().zip(&forced).position(|(a, b)| a != b);
    assert!(
        first.is_none(),
        "{skip:?}: a skip moved the sound from value {first:?} (a block is {})",
        rig_block()
    );
}

/// Blocks a case plays, and the block its change comes before.
const ROUNDS: usize = 48;
const CHANGE: usize = 12;

/// A block, `change` made before block `CHANGE`.
fn changed_at(change: impl Fn(&mut InstRig)) -> impl Fn(&mut InstRig, usize) {
    move |rig: &mut InstRig, round: usize| {
        if round == CHANGE {
            change(rig);
        }
        rig.render(1);
    }
}

/// A FREQ route deleted mid-note glides out: its source keeps running
/// while the eased amount is above 0 (`Knobs::routes_read_bits`).
#[test]
fn a_freq_route_deleted_mid_note_glides_out_as_before() {
    let params = saw();
    let mut mods = matrix();
    mods.set_route_addr(ModSource::Lfo3.index(), FixedCol::Freq.addr(), 100);
    let delete = changed_at(|rig| {
        rig.shared.parts[0]
            .mod_state
            .clear_fixed(ModSource::Lfo3.index(), FixedCol::Freq);
    });
    same(Skip::Modulators, &params, &mods, delete);
}

/// An ENV → VCA route deleted mid-note ramps out from the last block's
/// amount: its ENV runs that block (`was`).
#[test]
fn an_env_vca_route_deleted_mid_note_ramps_out_as_before() {
    let params = saw();
    let mut mods = matrix();
    mods.set_route_addr(ModSource::Env1.index(), FixedCol::Vca.addr(), 127);
    let delete = changed_at(|rig| {
        rig.shared.parts[0]
            .mod_state
            .clear_fixed(ModSource::Env1.index(), FixedCol::Vca);
    });
    same(Skip::Modulators, &params, &mods, delete);
}

/// A LEVEL-0 operator under a route is prepared while its offset is 0 or
/// below (an attack's start): it is not idle (`!routed`).
#[test]
fn a_routed_level_0_operator_plays_as_before() {
    let mut params = saw();
    params.envelopes[0].attack = 0.4;
    let mut mods = matrix();
    let level = ParamAddr::new(BlockRef::AlgoOp(Op::B), AlgoOpParams::LEVEL);
    assert!(
        mods.set_route_addr(ModSource::Env1.index(), level, 127),
        "ENV1 into op 2's LEVEL refused"
    );
    same(Skip::Operators, &params, &mods, |rig, _| rig.render(1));
}

/// FB at the open top moves `g` per sample: the cascade runs.
#[test]
fn fb_at_the_open_top_runs_the_cascade() {
    let mut params = saw();
    params.filter.cutoff = 20_000.0;
    params.filter.fb = 0.5;
    same(Skip::OpenTop, &params, &matrix(), |rig, _| rig.render(1));
}

/// A tap into FREQ at the open top moves `g` per sample: the cascade runs.
#[test]
fn a_tap_at_the_open_top_runs_the_cascade() {
    let mut params = saw();
    params.filter.cutoff = 20_000.0;
    params.algo_mut().expect("an ALGO Sound").ops[4].level = 99;
    params.taps.set(TapOp::Op5, FixedCol::Freq, 64);
    same(Skip::OpenTop, &params, &matrix(), |rig, _| rig.render(1));
}

/// Fully open and unrouted, the voice plays its input: the same bits with
/// the cascade idle or run.
#[test]
fn the_idle_open_top_plays_its_input() {
    let mut params = saw();
    params.filter.cutoff = 20_000.0;
    same(Skip::OpenTop, &params, &matrix(), |rig, _| rig.render(1));
}

/// A CUTOFF knob down from the top starts the cascade from rest: not the
/// bits of the cascade that ran (ADR 0374, decision 2).
#[test]
fn leaving_the_top_starts_from_rest() {
    let _g = locked();
    let mut params = saw();
    params.filter.cutoff = 20_000.0;
    let down = changed_at(|rig| rig.shared.parts[0].params.filter.cutoff = 2_000.0);
    let idle = played(&params, &matrix(), &[], &down);
    let run = played(&params, &matrix(), &[Skip::OpenTop], &down);
    let split = CHANGE * rig_block();
    assert_eq!(idle[..split], run[..split], "the top plays its input");
    assert_ne!(idle, run, "the cascade starts from rest below it");
}
