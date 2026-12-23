// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! ADR 0375: a table operator that can't sound takes no pitch, mip or
//! gain. Stored Sounds render bit for bit (the goldens and every factory
//! Sound); these pin the skip and the one place it shows, a LEVEL raised
//! mid-note.

use chimera_core::dsp::algo::params::AlgoParams;
use chimera_core::dsp::algo::waves::WaveId;
use chimera_core::dsp::engines::{EngineCtx, EngineSlot};
use chimera_core::dsp::modal::SymPool;
use chimera_core::dsp::voice::Voice;
use chimera_core::modulation::ModState;
use chimera_core::params::{EngineType, ParamSnapshot};
use chimera_core::project::PartId;
use chimera_core::source_table::GateView;
use chimera_core::{MidiNote, Velocity};
use chimera_hal::{BLOCK_SIZE, SAMPLE_RATE};

type Block = [f32; BLOCK_SIZE];

/// `blocks` of `voice` on `params`, `mods`; every block's bits.
fn run(voice: &mut Voice, params: &ParamSnapshot, mods: &ModState, blocks: usize) -> Vec<u32> {
    let mut pool = SymPool::boxed();
    let none = GateView::empty();
    let ctx = &mut EngineCtx {
        sym: &mut pool,
        streams: None,
        src: &none,
        part: PartId::ALL[0],
        tune: 0.0,
    };
    let mut out = Vec::new();
    for _ in 0..blocks {
        let mut block: Block = [0.0; BLOCK_SIZE];
        voice.render(&mut block, params, mods, ctx);
        out.extend(block.iter().map(|sample| sample.to_bits()));
    }
    out
}

fn started(params: &ParamSnapshot) -> Voice {
    let mut pool = SymPool::boxed();
    let none = GateView::empty();
    let ctx = &mut EngineCtx {
        sym: &mut pool,
        streams: None,
        src: &none,
        part: PartId::ALL[0],
        tune: 0.0,
    };
    let mut voice = Voice::new(SAMPLE_RATE);
    voice.note_on(
        MidiNote::new(48).unwrap(),
        Velocity::DEFAULT,
        params,
        None,
        ctx,
    );
    voice
}

fn one_op() -> ParamSnapshot {
    let mut params = ParamSnapshot::for_engine(EngineType::Algo);
    *params.algo_mut().expect("an ALGO Sound") = AlgoParams::single(WaveId::SAW);
    params
}

fn mip(voice: &Voice, op: usize) -> f32 {
    match voice.slot() {
        EngineSlot::Algo(algo) => algo.mip_at(op),
        EngineSlot::Modal(_)
        | EngineSlot::Tape(_)
        | EngineSlot::Va(_)
        | EngineSlot::Drum(_)
        | EngineSlot::Prism(_) => panic!("not ALGO"),
    }
}

#[test]
fn a_silent_operator_takes_no_mip() {
    let mut params = one_op();
    let mut voice = started(&params);
    run(&mut voice, &params, &ModState::with_sources(8), 4);
    let (sounding, silent) = (mip(&voice, 0), mip(&voice, 1));
    // Four octaves up: the sounding operator's mip follows, the silent
    // one's holds.
    params.pitch.pitch = 48.0;
    run(&mut voice, &params, &ModState::with_sources(8), 12);
    assert!(
        mip(&voice, 0) > sounding,
        "the sounding operator's mip held"
    );
    assert_eq!(mip(&voice, 1).to_bits(), silent.to_bits());
}

/// The edge (ADR 0375): a LEVEL raised mid-note sounds at once and its
/// mip catches up within a block a mip.
#[test]
fn a_silent_operator_raised_mid_note_sounds_and_catches_up() {
    let mut params = one_op();
    let mut voice = started(&params);
    let mut alone = started(&params);
    params.pitch.pitch = 48.0;
    run(&mut voice, &params, &ModState::with_sources(8), 8);
    run(&mut alone, &params, &ModState::with_sources(8), 8);
    let held = mip(&voice, 1);
    let mut raised = params.clone();
    raised.algo_mut().expect("an ALGO Sound").ops[1].level = 99;
    let with = run(&mut voice, &raised, &ModState::with_sources(8), 10);
    let without = run(&mut alone, &params, &ModState::with_sources(8), 10);
    assert_ne!(with, without);
    assert!(
        with.iter().all(|&bits| f32::from_bits(bits).is_finite()),
        "a raised operator played a non-finite sample"
    );
    assert!(
        mip(&voice, 1) > held,
        "a raised operator's mip didn't catch up"
    );
}
