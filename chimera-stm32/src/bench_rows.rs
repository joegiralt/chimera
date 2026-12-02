// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bench rows kept out of `bench.rs` (its size is held, ADR 0342).

use chimera_engine::dsp::filter::FilterMode;
use chimera_engine::dsp::modulator::{EnvForm, EnvType, Func};
use chimera_engine::instrument::PartAudio;
use chimera_engine::modulation::{CUTOFF, MAX_MOD_SOURCES, ModSource, ModState};
use chimera_engine::params::ParamSnapshot;

/// ENV TOP: 1 OP (`one_op`) through CLEAN LP4 at 16 kHz, ENV 2 cycling
/// (BURST CYC) into CUTOFF at 127, so each cycle sweeps the cutoff across
/// the open top's band (ADR 0338): its moving path and the band's lift,
/// every block. Its bill is CLEAN MOVE's and the open top's (ADR 0371).
pub fn env_top(part: &mut PartAudio, one_op: fn(&mut PartAudio) -> &mut ParamSnapshot) {
    let params = one_op(part);
    assert!(params.filter.set_mode(FilterMode::Lp24));
    params.filter.cutoff = 16_000.0;
    let env = &mut params.envelopes[1];
    env.env_type = EnvType::B;
    env.func.set_func(Func::Burst(EnvForm::Cycle));
    env.func.shape = 0.8;
    let mut mods = ModState::with_sources(MAX_MOD_SOURCES);
    mods.set_route_addr(ModSource::Env2.index(), CUTOFF, 127);
    *part.mod_state = mods;
}
