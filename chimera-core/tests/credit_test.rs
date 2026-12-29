// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The bill's credits for the stages a Sound skips (ADR 0404): each term
//! against the whole bill (`Skip::Credits` forced, as with bank 2 closed).

use chimera_core::addr::{BlockRef, ParamAddr};
use chimera_core::dsp::algo::algorithms::{AlgoId, plan};
use chimera_core::dsp::algo::kinds::OpKind;
use chimera_core::dsp::algo::waves::WaveId;
use chimera_core::dsp::engines::pitch_ramps;
use chimera_core::dsp::filter::{FilterKind, FilterMode};
use chimera_core::dsp::modulator::{EnvForm, EnvType, Func, LfoForm};
use chimera_core::dsp::skips::{Skip, force};
use chimera_core::dsp::voice::Voice;
use chimera_core::modulation::{CUTOFF, MAX_MOD_SOURCES, ModSource, ModState, VCA};
use chimera_core::params::PitchParams;
use chimera_core::params::{EngineType, ParamSnapshot};

/// What `params` under `mods` is credited: its whole bill less its bill.
fn credit(params: &ParamSnapshot, mods: &ModState) -> u32 {
    force(&[Skip::Credits]);
    let whole = Voice::cost(params, mods).0;
    force(&[]);
    whole - Voice::cost(params, mods).0
}

/// 1 OP: A1's first operator sounding, the wave `wave`.
fn one_op(wave: WaveId) -> ParamSnapshot {
    let mut params = ParamSnapshot::for_engine(EngineType::Algo);
    for (idx, op) in params
        .algo_mut()
        .expect("an ALGO Sound")
        .ops
        .iter_mut()
        .enumerate()
    {
        op.level = if idx == 0 { 99 } else { 0 };
    }
    params
        .algo_mut()
        .expect("an ALGO Sound")
        .try_set_kind(0, OpKind::Table(wave))
        .unwrap();
    params
}

fn routes(list: &[(ModSource, chimera_core::addr::ParamAddr)]) -> ModState {
    let mut mods = ModState::with_sources(MAX_MOD_SOURCES);
    for &(source, addr) in list {
        assert!(mods.set_route_addr(source.index(), addr, 64), "the route");
    }
    mods
}

#[test]
fn a_voice_is_credited_the_stages_its_sound_skips() {
    const ENV: u32 = 15;
    const CLEAN: u32 = 65;
    const SINE: u32 = 15;
    const B_ENV: u32 = 30;
    let none = routes(&[]);
    let saw = one_op(WaveId::SAW);
    // Three ENVs no route reads and CLEAN LP4 at rest.
    assert_eq!(credit(&saw, &none), 3 * ENV + CLEAN);
    // A sine among sines reads one table; beside a saw it reads two.
    assert_eq!(credit(&one_op(WaveId::W1), &none), 3 * ENV + CLEAN + SINE);
    let mut pair = one_op(WaveId::W1);
    pair.algo_mut().expect("an ALGO Sound").ops[1].level = 99;
    assert_eq!(credit(&pair, &none), 3 * ENV + CLEAN + 2 * SINE);
    pair.algo_mut()
        .expect("an ALGO Sound")
        .try_set_kind(1, OpKind::Table(WaveId::SAW))
        .unwrap();
    assert_eq!(credit(&pair, &none), 3 * ENV + CLEAN);
    // An ENV a route reads runs, at any amount; an LFO keeps its bill.
    let vca = routes(&[(ModSource::Env2, VCA)]);
    assert_eq!(credit(&saw, &vca), 2 * ENV + CLEAN);
    let mut zero = vca.clone();
    assert!(
        zero.set_route_addr(ModSource::Env1.index(), VCA, 0),
        "the route"
    );
    assert_eq!(credit(&saw, &zero), ENV + CLEAN);
    let lfo = routes(&[(ModSource::Lfo1, VCA)]);
    assert_eq!(credit(&saw, &lfo), 3 * ENV + CLEAN);
    // Type B on the VCA: ENV mode fills in stretches, an LFO form doesn't.
    let mut typed = saw.clone();
    typed.envelopes[1].env_type = EnvType::B;
    typed.envelopes[1].func.set_func(Func::Env(EnvForm::Ad));
    assert_eq!(credit(&typed, &vca), 2 * ENV + CLEAN + B_ENV);
    typed.envelopes[1].func.set_func(Func::Lfo(LfoForm::Free));
    assert_eq!(credit(&typed, &vca), 2 * ENV + CLEAN);
    // CLEAN's cascade runs off the top, in another MODE, under a route,
    // under FB and on another KIND.
    let mut low = saw.clone();
    low.filter.cutoff = 19_000.0;
    assert_eq!(credit(&low, &none), 3 * ENV);
    let mut lp2 = saw.clone();
    assert!(lp2.filter.set_mode(FilterMode::Lp12), "LP2");
    assert_eq!(credit(&lp2, &none), 3 * ENV);
    assert_eq!(credit(&saw, &routes(&[(ModSource::Vel, CUTOFF)])), 3 * ENV);
    let mut fed = saw.clone();
    fed.filter.fb = 0.5;
    assert_eq!(credit(&fed, &none), 3 * ENV);
    let mut sem = saw.clone();
    sem.filter.set_kind(FilterKind::Sem);
    assert_eq!(credit(&sem, &none), 3 * ENV);
    // The one-table loop never runs under a fast pitch route's ramps
    // (`render_ramped`): no sine credit there.
    let pitch = ParamAddr::new(BlockRef::Pitch, PitchParams::PITCH);
    let ramped = routes(&[(ModSource::Lfo1, pitch)]);
    assert!(pitch_ramps(&ramped), "LFO1 into PITCH ramps");
    assert_eq!(credit(&one_op(WaveId::W1), &ramped), 3 * ENV + CLEAN);
    // No pair of the 32 algorithms links late today; one that did would
    // bill its sines whole (`Credit::sines`).
    let late = (0..32)
        .flat_map(|first| (0..32).map(move |second| (first, second)))
        .filter_map(|(first, second)| {
            Some((AlgoId::from_index(first)?, AlgoId::from_index(second)?))
        })
        .find(|&(first, second)| plan(first, second).delayed != 0);
    assert_eq!(late, None, "a pair links late: pin its sines' bill here");
    // VA takes the ENV term alone, at its own figure; MODAL, TAPE and
    // DRUM bill whole.
    let va = ParamSnapshot::for_engine(EngineType::Va);
    assert_eq!(credit(&va, &none), 3 * 10);
    for engine in [EngineType::Modal, EngineType::Tape, EngineType::Drum] {
        assert_eq!(
            credit(&ParamSnapshot::for_engine(engine), &none),
            0,
            "{engine:?}"
        );
    }
}
