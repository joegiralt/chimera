// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::describe::{
    PanelName, env_variant, filter_variant, fx_variant, lfo_variant, machine_variant,
    modal_variant, op_variant, tape_variant,
};
use crate::addr::Op;
use crate::dsp::drum::types::{Kit, PadId};
use crate::dsp::modulator::{EnvSlot, LfoSlot};
use crate::ui::view::SlotCtx;
use chimera_engine::params::EngineType;

/// The most panels an engine reports: DRUM's FX, its ENVs and LFOs, and
/// each pad's filter and machine.
pub(super) const PANELS: usize = 1 + EnvSlot::ALL.len() + LfoSlot::ALL.len() + 2 * PadId::ALL.len();

/// Panel `i` of `engine`'s, in the order `since` lists them: names from
/// `describe`'s own table (`PanelName`).
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.shown_at"))]
pub(super) fn shown_at(engine: EngineType, mut i: usize) -> Option<Shown> {
    let filter = match engine {
        EngineType::Drum => 0,
        EngineType::Algo
        | EngineType::Modal
        | EngineType::Tape
        | EngineType::Va
        | EngineType::Prism => 1,
    };
    if i < filter {
        return Some(Shown::Filter);
    }
    i -= filter;
    if i == 0 {
        return Some(Shown::Fx);
    }
    i -= 1;
    if let Some(&s) = EnvSlot::ALL.get(i) {
        return Some(Shown::Env(s));
    }
    i -= EnvSlot::ALL.len();
    if let Some(&s) = LfoSlot::ALL.get(i) {
        return Some(Shown::Lfo(s));
    }
    i -= LfoSlot::ALL.len();
    match engine {
        EngineType::Algo => Op::ALL.get(i).map(|&o| Shown::Op(o)),
        EngineType::Modal => (i == 0).then_some(Shown::Resonator),
        EngineType::Tape => (i == 0).then_some(Shown::Machine),
        EngineType::Va | EngineType::Prism => None,
        EngineType::Drum => {
            let pad = *PadId::ALL.get(i / 2)?;
            Some(if i.is_multiple_of(2) {
                Shown::PadFilter(pad)
            } else {
                Shown::PadMachine(pad)
            })
        }
    }
}

/// A panel `since` reports a variant of: a variant panel, never a page's
/// own cells or a route (`PanelName` names those too, for `describe`).
#[derive(Clone, Copy)]
pub(super) enum Shown {
    Filter,
    Fx,
    Env(EnvSlot),
    Lfo(LfoSlot),
    Op(Op),
    Resonator,
    Machine,
    PadFilter(PadId),
    PadMachine(PadId),
}

impl Shown {
    /// Its name, from `describe`'s one table.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.shown_name")
    )]
    pub(super) fn name(self) -> PanelName {
        match self {
            Shown::Filter => PanelName::Filter,
            Shown::Fx => PanelName::Fx,
            Shown::Env(s) => PanelName::Env(s),
            Shown::Lfo(s) => PanelName::Lfo(s),
            Shown::Op(o) => PanelName::Op(o),
            Shown::Resonator => PanelName::Resonator,
            Shown::Machine => PanelName::Machine,
            Shown::PadFilter(p) => PanelName::PadFilter(p),
            Shown::PadMachine(p) => PanelName::PadMachine(p),
        }
    }
}

/// Panel `n`'s variant now.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.since.variant_of")
)]
fn variant_of(n: Shown, c: &SlotCtx, kit: &Kit) -> &'static str {
    match n {
        Shown::Filter => filter_variant(c.kind),
        Shown::Fx => fx_variant(c.fx),
        Shown::Env(s) => env_variant(c.envs[s.index()]),
        Shown::Lfo(s) => lfo_variant(c.lfos[s.index()]),
        Shown::Op(o) => op_variant(c.op_kinds[o.index()]),
        Shown::Resonator => modal_variant(c.model),
        Shown::Machine => tape_variant(c.tape),
        Shown::PadFilter(p) => filter_variant(kit.pad(p).sound().filter().kind()),
        Shown::PadMachine(p) => machine_variant(kit.pad(p).machine()),
    }
}

/// Every panel as it was: one `str` compare each (a whole-array compare
/// would be a slice compare instantiated into bank 1).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.since.same_panels")
)]
pub(super) fn same_panels(now: &[&'static str; PANELS], was: &[&'static str; PANELS]) -> bool {
    let mut i = 0;
    while i < PANELS {
        if now[i] != was[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Each panel's variant under `engine`, in `shown_at` order; the rest empty.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.panels"))]
pub(super) fn panels(engine: EngineType, c: &SlotCtx, kit: &Kit) -> [&'static str; PANELS] {
    let mut v = [""; PANELS];
    let mut i = 0;
    while let Some(s) = shown_at(engine, i) {
        if let Some(slot) = v.get_mut(i) {
            *slot = variant_of(s, c, kit);
        }
        i += 1;
    }
    v
}

/// How many panels `engine` reports: for the test that `PANELS` holds them.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.since.panels_used")
)]
pub fn panels_used(engine: EngineType) -> usize {
    let mut i = 0;
    while shown_at(engine, i).is_some() {
        i += 1;
    }
    i
}

/// `PANELS`, for the same test.
pub const PANELS_MAX: usize = PANELS;
