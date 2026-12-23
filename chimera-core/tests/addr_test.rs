// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Semantic addresses (spec §2) and `ParamSnapshot::block(_mut)`.

use chimera_core::addr::{BlockRead, BlockRef, Blocks, Op, OpOutOfRange, ParamAddr};
use chimera_core::dsp::algo::params::{AlgoOpParams, AlgoParams};
use chimera_core::dsp::modal::ModalParams;
use chimera_core::dsp::modulator::EnvSlot;
use chimera_core::dsp::va::VaParams;
use chimera_core::dsp::voice_fx::params::VoiceFxParams as X;
use chimera_core::params::{
    EngineType, EnvParams, FilterParams, OutParams, ParamSnapshot, PitchParams,
};
use chimera_core::preset::Performance;
use chimera_core::project::PartId;

#[test]
fn op_rejects_out_of_range() {
    for (i, op) in Op::ALL.iter().enumerate() {
        assert_eq!(Op::try_from(i as u8), Ok(*op));
        assert_eq!(op.index(), i);
    }
    assert_eq!(Op::try_from(6), Err(OpOutOfRange(6)));
    assert_eq!(Op::try_from(255), Err(OpOutOfRange(255)));
}

#[test]
fn op_nudge_clamps() {
    assert_eq!(Op::A.nudged(-1), Op::A);
    assert_eq!(Op::A.nudged(2), Op::C);
    assert_eq!(Op::C.nudged(127), Op::F);
    assert_eq!(Op::F.nudged(-128), Op::A);
}

#[test]
fn block_ref_all_has_no_duplicates() {
    for (i, b) in BlockRef::ALL.iter().enumerate() {
        assert!(!BlockRef::ALL[..i].contains(b), "{b:?} listed twice");
    }
}

/// `block()` hands out the instance whose spec table `BlockRef::specs`
/// names; a Part view resolves every address but THEME, MIDI CONFIG, the channel
/// overview (the UI holds them) and ORBIT's (the project's), a Sound all
/// but the FX and the Part's own mix settings.
#[test]
fn block_and_specs_agree() {
    let mut perf = Performance::new();
    let part = perf.edit(PartId::ALL[0]);
    for b in BlockRef::ALL {
        if matches!(
            b,
            BlockRef::Theme | BlockRef::Midi | BlockRef::OrbitChords | BlockRef::OrbitRing(_)
        ) {
            assert!(part.block(b).is_none());
            assert!(ParamSnapshot::default().block(b).is_none());
            continue;
        }
        if matches!(
            b,
            BlockRef::Algo
                | BlockRef::AlgoOp(_)
                | BlockRef::Modal
                | BlockRef::TapeEngine
                | BlockRef::Va
                | BlockRef::PrismTone(_)
                | BlockRef::PrismMod(_)
        ) {
            // A Sound holds one engine's settings (ADR 0413): one engine
            // resolves each engine block.
            let snaps = EngineType::ALL.map(ParamSnapshot::for_engine);
            let owners: Vec<_> = snaps.iter().filter_map(|s| s.block(b)).collect();
            assert_eq!(owners.len(), 1, "{b:?}");
            assert!(core::ptr::eq(owners[0].specs(), b.specs()), "{b:?}");
            continue;
        }
        let blk = part.block(b).expect("a Part resolves every block");
        assert!(core::ptr::eq(blk.specs(), b.specs()), "{b:?}");
        let not_in_sound = matches!(
            b,
            BlockRef::Chorus
                | BlockRef::Delay
                | BlockRef::Reverb
                | BlockRef::Tape
                | BlockRef::Comp
                | BlockRef::Part
        );
        assert_eq!(
            ParamSnapshot::default().block(b).is_some(),
            !not_in_sound,
            "{b:?}"
        );
    }
}

#[test]
fn block_mut_reaches_the_named_instance() {
    let mut p = ParamSnapshot::default();
    p.block_mut(BlockRef::AlgoOp(Op::C))
        .unwrap()
        .set(AlgoOpParams::LEVEL, 42.0);
    assert_eq!(p.algo().ops[2].level, 42);
    p.block_mut(BlockRef::Env(EnvSlot::Env2))
        .unwrap()
        .set(EnvParams::ATTACK, 0.5);
    assert_eq!(p.envelopes[1].attack, 0.5);
    assert_eq!(p.envelopes[0].attack, 0.189);
    p.block_mut(BlockRef::Out)
        .unwrap()
        .set(OutParams::VOLUME, 0.25);
    assert_eq!(p.out.volume, 0.25);
    assert_eq!(p.block(BlockRef::Out).unwrap().get(OutParams::VOLUME), 0.25);
}

/// Spec §4: exactly these are modulatable (read by `Voice` per block).
#[test]
fn modulatable_addresses_are_exactly_the_spec_list() {
    let mut want = vec![
        ParamAddr::new(BlockRef::Filter, FilterParams::CUTOFF),
        ParamAddr::new(BlockRef::Filter, FilterParams::RESONANCE),
        ParamAddr::new(BlockRef::Filter, FilterParams::LEVEL),
        ParamAddr::new(BlockRef::Filter, FilterParams::STAB),
        ParamAddr::new(BlockRef::Filter, FilterParams::FB),
        ParamAddr::new(BlockRef::Filter, FilterParams::MORPH),
        ParamAddr::new(BlockRef::Out, OutParams::VOLUME),
        // Each note's place (ADR 0294).
        ParamAddr::new(BlockRef::Out, OutParams::PAN),
        ParamAddr::new(BlockRef::Out, OutParams::VCA),
        // The VCA's gate (ADR 0195).
        ParamAddr::new(BlockRef::Out, OutParams::LPG),
        ParamAddr::new(BlockRef::Out, OutParams::DECAY),
        ParamAddr::new(BlockRef::Out, OutParams::STRIKE),
        ParamAddr::new(BlockRef::Pitch, PitchParams::PITCH),
        ParamAddr::new(BlockRef::Pitch, PitchParams::FINE),
    ];
    for id in [X::P1, X::P2, X::P3, X::MIX] {
        want.push(ParamAddr::new(BlockRef::VoiceFx, id));
    }
    want.push(ParamAddr::new(BlockRef::Algo, AlgoParams::MORPH));
    want.push(ParamAddr::new(BlockRef::Algo, AlgoParams::VOWEL));
    for id in [
        ModalParams::STRUCTURE,
        ModalParams::BRIGHT,
        ModalParams::DAMP,
        ModalParams::POS,
    ] {
        want.push(ParamAddr::new(BlockRef::Modal, id));
    }
    for id in [
        VaParams::WAVE1,
        VaParams::WAVE2,
        VaParams::AMOUNT,
        VaParams::SUB,
        VaParams::STAB,
        VaParams::CRSE1,
        VaParams::FINE1,
        VaParams::SHAPE1,
        VaParams::CRSE2,
        VaParams::FINE2,
        VaParams::SHAPE2,
        VaParams::NOISE,
    ] {
        want.push(ParamAddr::new(BlockRef::Va, id));
    }
    for op in Op::ALL {
        for id in [AlgoOpParams::LEVEL, AlgoOpParams::FRMT, AlgoOpParams::BW] {
            want.push(ParamAddr::new(BlockRef::AlgoOp(op), id));
        }
    }
    // TAPE's five macros and ONE's START (private #698).
    for id in [
        chimera_core::dsp::tape_engine::TapeEngineParams::START,
        chimera_core::dsp::tape_engine::TapeEngineParams::POSITION,
        chimera_core::dsp::tape_engine::TapeEngineParams::MOTION,
        chimera_core::dsp::tape_engine::TapeEngineParams::TAPE,
        chimera_core::dsp::tape_engine::TapeEngineParams::AGE,
        chimera_core::dsp::tape_engine::TapeEngineParams::SIZE,
    ] {
        want.push(ParamAddr::new(BlockRef::TapeEngine, id));
    }
    for s in EnvSlot::ALL {
        for id in [
            EnvParams::LEVEL,
            EnvParams::TIME,
            EnvParams::RISE,
            EnvParams::FALL,
            EnvParams::SHAPE,
        ] {
            want.push(ParamAddr::new(BlockRef::Env(s), id));
        }
    }
    // Each LFO's DEPTH (private #876).
    for s in chimera_core::dsp::modulator::LfoSlot::ALL {
        want.push(ParamAddr::new(
            BlockRef::Lfo(s),
            chimera_core::dsp::lfo::LfoParams::DEPTH,
        ));
    }
    let got: Vec<ParamAddr> = BlockRef::ALL
        .iter()
        .flat_map(|&b| b.specs().iter().map(move |s| ParamAddr::new(b, s.id)))
        .filter(|a| a.modulatable())
        .collect();
    assert_eq!(got.len(), want.len());
    for a in &want {
        assert!(got.contains(a), "{a:?} should be modulatable");
    }
}

#[test]
fn unknown_param_has_no_spec_and_is_not_modulatable() {
    let a = ParamAddr::new(BlockRef::Algo, chimera_core::block::ParamId(99));
    assert!(a.spec().is_none());
    assert!(!a.modulatable());
}
