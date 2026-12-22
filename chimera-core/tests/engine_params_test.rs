// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A snapshot holds one engine's settings (ADR 0413): another engine's
//! read neutral, and their blocks are refused.

use chimera_core::addr::{BlockRead, BlockRef, Blocks};
use chimera_core::dsp::algo::params::AlgoParams;
use chimera_core::params::{EngineType, ParamSnapshot};

#[test]
fn foreign_block_is_refused() {
    let mut params = ParamSnapshot::for_engine(EngineType::Algo);
    assert!(params.block_mut(BlockRef::TapeEngine).is_none());
    assert!(params.block(BlockRef::TapeEngine).is_none());
    assert!(params.block_mut(BlockRef::Algo).is_some());
}

#[test]
fn foreign_read_is_neutral() {
    let mut params = ParamSnapshot::for_engine(EngineType::Va);
    assert_eq!(params.algo(), &AlgoParams::DEFAULT);
    assert!(params.algo_mut().is_none());
}

#[test]
fn engine_follows_its_params() {
    for engine in EngineType::ALL {
        assert_eq!(ParamSnapshot::for_engine(engine).engine(), engine);
    }
}

/// MODAL's const DAMP is the v1 map's, to the bit.
#[test]
fn default_damp_is_v1s() {
    use chimera_core::dsp::modal::{ModalParams, damp_from_v1_decay};
    assert_eq!(
        ModalParams::DEFAULT.damp.to_bits(),
        damp_from_v1_decay(0.3).to_bits()
    );
}
