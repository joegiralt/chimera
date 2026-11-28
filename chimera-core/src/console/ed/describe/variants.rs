// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt::{self, Write};

use crate::addr::{BlockRef, ParamAddr};
use crate::dsp::algo::kinds::OpKind;
use crate::dsp::delay::DelaySync;
use crate::dsp::drum::types::PadMachine;
use crate::dsp::filter::{FilterKind, KIND_NAMES};
use crate::dsp::modal::ResonatorMode;
use crate::dsp::modulator::{EnvSpeed, Func, LfoForm};
use crate::dsp::reverb::ReverbType;
use crate::dsp::tape_engine::params::{TapeEngineParams, TapeMachine};
use crate::dsp::voice_fx::params::FxType;
use crate::ui::view::{EnvKind, LfoKind};
use chimera_engine::dsp::drum::params::PadParams;
use chimera_engine::dsp::modal::ModalParams;

use super::{A_FAST, A_MED, A_SLOW, B_BURST, B_ENV, B_LFO, B_LFV, FUNC, FUNC_LFV, TABLE, names};

/// A variant as one token: a name's spaces as `-` (`TONE KICK` is
/// `TONE-KICK`). `since` writes them the same way.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.variant_token")
)]
pub(super) fn variant_token(name: &str, w: &mut dyn Write) -> fmt::Result {
    for c in name.chars() {
        w.write_char(if c == ' ' { '-' } else { c })?;
    }
    Ok(())
}

/// A panel's variant names; `since` reports the same ones.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.filter_variant")
)]
pub fn filter_variant(k: FilterKind) -> &'static str {
    let i = FilterKind::BUILT.iter().position(|&b| b == k).unwrap_or(0);
    KIND_NAMES[i]
}

#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.fx_variant")
)]
pub fn fx_variant(t: FxType) -> &'static str {
    let i = FxType::LIST.iter().position(|&b| b == t).unwrap_or(0);
    FxType::NAMES[i]
}

/// The delay's TIME cell's panel, by SYNC's option name.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.delay_variant")
)]
pub fn delay_variant(s: DelaySync) -> &'static str {
    match s {
        DelaySync::Free => DelaySync::NAMES[0],
        DelaySync::Sync => DelaySync::NAMES[1],
    }
}

/// A reverb TYPE's panel, by its option name.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.reverb_variant")
)]
pub fn reverb_variant(t: ReverbType) -> &'static str {
    let n = &ReverbType::NAMES;
    match t {
        ReverbType::Quad => n[0],
        ReverbType::Room => n[1],
        ReverbType::Hall => n[2],
        ReverbType::Bloom => n[3],
        ReverbType::Gate => n[4],
        ReverbType::Reverse => n[5],
    }
}

/// One name for each panel `mod_panel::env_panel` has.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.env_variant")
)]
pub fn env_variant(k: EnvKind) -> &'static str {
    match k {
        EnvKind::A(EnvSpeed::Fast) => A_FAST.get(),
        EnvKind::A(EnvSpeed::Med) => A_MED.get(),
        EnvKind::A(EnvSpeed::Slow) => A_SLOW.get(),
        EnvKind::B(Func::Env(_)) => B_ENV.get(),
        EnvKind::B(Func::Lfo(LfoForm::Lfv)) => B_LFV.get(),
        EnvKind::B(Func::Lfo(_)) => B_LFO.get(),
        EnvKind::B(Func::Burst(_)) => B_BURST.get(),
    }
}

#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.lfo_variant")
)]
pub fn lfo_variant(k: LfoKind) -> &'static str {
    match k {
        LfoKind::Classic => "CLASSIC",
        LfoKind::Func(LfoForm::Lfv) => FUNC_LFV.get(),
        LfoKind::Func(_) => FUNC.get(),
    }
}

#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.op_variant")
)]
pub fn op_variant(k: OpKind) -> &'static str {
    match k {
        OpKind::Table(_) => TABLE.get(),
        OpKind::Formant => "FORMANT",
        OpKind::Noise => "NOISE",
    }
}

/// Option `i`'s name of `a`'s choice: a variant named by the box's word.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.option_name")
)]
fn option_name(a: ParamAddr, i: usize) -> &'static str {
    a.spec()
        .and_then(|s| names(s.fmt))
        .and_then(|n| n.get(i).copied())
        .unwrap_or("-")
}

/// MODAL's MODEL, by its option name.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.modal_variant")
)]
pub fn modal_variant(m: ResonatorMode) -> &'static str {
    option_name(
        ParamAddr::new(BlockRef::Modal, ModalParams::MODE),
        m as usize,
    )
}

/// TAPE's MODEL, by its option name.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.tape_variant")
)]
pub fn tape_variant(t: TapeMachine) -> &'static str {
    option_name(
        ParamAddr::new(BlockRef::TapeEngine, TapeEngineParams::MODEL),
        usize::from(t.index()),
    )
}

/// A pad's MACHINE, by its option name.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.machine_variant")
)]
pub fn machine_variant(m: PadMachine) -> &'static str {
    option_name(ParamAddr::new(BlockRef::Pad, PadParams::MACHINE), m.index())
}
