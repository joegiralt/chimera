// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt::{self, Write};

use super::super::EdAddr;
use super::super::schema::Round;
use crate::addr::{BlockRef, Op, ParamAddr, Tone};
use crate::dsp::prism::params::ToneParams;
use crate::ui::prism::{PrismCell, ToneSel};
use crate::dsp::algo::kinds::OpKind;
use crate::dsp::delay::DelaySync;
use crate::dsp::drum::sound::RouteId;
use crate::dsp::drum::types::PadMachine;
use crate::dsp::filter::FilterKind;
use crate::dsp::modal::ResonatorMode;
use crate::dsp::modulator::{EnvSlot, LfoSlot};
use crate::dsp::reverb::ReverbType;
use crate::dsp::tape_engine::params::TapeMachine;
use crate::dsp::voice_fx::params::FxType;
use crate::ui::block_def::{BlockDef, SlotBinding};
use crate::ui::reverb_panel;
use crate::ui::view::{self, EnvKind, LfoKind, SlotCtx, View};

use super::variants::{
    delay_variant, env_variant, filter_variant, fx_variant, lfo_variant, machine_variant,
    modal_variant, op_variant, reverb_variant, tape_variant,
};
use super::{Axis, Cell, DELAY_SYNCS, ENVS, LFOS, MODELS, OPS, PanelName, axis_of};

/// A page's panels: what its cells resolve against, one per variant.
#[derive(Clone, Copy)]
pub(super) enum Group {
    Fixed,
    Filter(FilterKind),
    Fx(FxType),
    Env(EnvSlot, EnvKind),
    Lfo(LfoSlot, LfoKind),
    Op(Op, OpKind),
    Modal(ResonatorMode),
    Tape(TapeMachine),
    Machine(PadMachine),
    Route(RouteId),
    Reverb(ReverbType),
    Delay(DelaySync),
    Tone(Tone),
}

impl Group {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.describe.axis"))]
    pub(super) fn axis(self) -> Axis {
        match self {
            Group::Fixed => Axis::Fixed,
            Group::Filter(_) => Axis::Filter,
            Group::Fx(_) => Axis::Fx,
            Group::Env(s, _) => Axis::Env(s),
            Group::Lfo(s, _) => Axis::Lfo(s),
            Group::Op(o, _) => Axis::Op(o),
            Group::Modal(_) => Axis::Modal,
            Group::Tape(_) => Axis::Tape,
            Group::Machine(_) => Axis::Machine,
            Group::Route(_) => Axis::Route,
            Group::Reverb(_) => Axis::Reverb,
            Group::Delay(_) => Axis::Delay,
            Group::Tone(_) => Axis::Tone,
        }
    }

    /// `panel <name> <variant>`.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.describe.write_head")
    )]
    pub(super) fn write_head(self, name: PanelName, w: &mut dyn Write) -> fmt::Result {
        name.line(self.variant(), w)
    }

    /// Its panel's name on `def`, a page of round `r`; `None` for a pad's
    /// group off a pad's page (no chain has one).
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.describe.name"))]
    pub(super) fn name(self, def: &'static BlockDef, r: Round) -> Option<PanelName> {
        Some(match (self, r.pad()) {
            (Group::Fixed, _) => PanelName::Page(def.short, r),
            (Group::Filter(_), Some(p)) => PanelName::PadFilter(p),
            (Group::Filter(_), None) => PanelName::Filter,
            (Group::Fx(_), _) => PanelName::Fx,
            (Group::Env(s, _), _) => PanelName::Env(s),
            (Group::Lfo(s, _), _) => PanelName::Lfo(s),
            (Group::Op(o, _), _) => PanelName::Op(o),
            (Group::Modal(_), _) => PanelName::Resonator,
            (Group::Tape(_), _) => PanelName::Machine,
            (Group::Machine(_), Some(p)) => PanelName::PadMachine(p),
            (Group::Route(rt), Some(p)) => PanelName::PadRoute(p, rt),
            (Group::Machine(_) | Group::Route(_), None) => return None,
            (Group::Reverb(_), _) => PanelName::Reverb,
            (Group::Delay(_), _) => PanelName::Delay,
            (Group::Tone(tone), _) => PanelName::Tone(tone),
        })
    }

    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.describe.variant")
    )]
    fn variant(self) -> &'static str {
        match self {
            Group::Fixed | Group::Route(_) | Group::Tone(_) => "-",
            Group::Filter(k) => filter_variant(k),
            Group::Fx(t) => fx_variant(t),
            Group::Env(_, k) => env_variant(k),
            Group::Lfo(_, k) => lfo_variant(k),
            Group::Op(_, k) => op_variant(k),
            Group::Modal(m) => modal_variant(m),
            Group::Tape(t) => tape_variant(t),
            Group::Machine(m) => machine_variant(m),
            Group::Reverb(t) => reverb_variant(t),
            Group::Delay(s) => delay_variant(s),
        }
    }

    /// `base` with this group's axis set to its variant.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.describe.ctx"))]
    pub(super) fn ctx(self, base: SlotCtx) -> SlotCtx {
        let mut c = base;
        match self {
            Group::Fixed => {}
            Group::Filter(k) => {
                c.kind = k;
                c.pad_kind = k;
            }
            Group::Fx(t) => c.fx = t,
            Group::Env(s, k) => c.envs[s.index()] = k,
            Group::Lfo(s, k) => c.lfos[s.index()] = k,
            Group::Op(o, k) => c.op_kinds[o.index()] = k,
            Group::Modal(m) => c.model = m,
            Group::Tape(t) => c.tape = t,
            Group::Machine(m) => c.pad = Some(m),
            Group::Route(r) => c.route = r,
            Group::Reverb(t) => c.rev = t,
            Group::Delay(s) => c.delay_sync = s.played(),
            Group::Tone(tone) => c.prism.sel = crate::ui::prism::ToneSel::One(tone),
        }
        c
    }

    /// Slot `i` of `def` under this group, on a page of round `r`.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.describe.cell"))]
    pub(super) fn cell(self, def: &BlockDef, i: usize, ctx: &SlotCtx, r: Round) -> Option<Cell> {
        let slot = def.params.get(i)?;
        if axis_of(slot.binding)? != self.axis() {
            return None;
        }
        if let Some(cell) = tone_cell(slot.binding, ctx, r) {
            return cell;
        }
        match view::view(def, i, ctx) {
            View::Param {
                addr, label, fmt, ..
            } => Some(Cell::Param {
                addr: EdAddr::shown(addr, r)?,
                label,
                fmt,
            }),
            View::Route { label, route } => Some(Cell::Route(label, route)),
            View::Source(_) => Some(Cell::Source(slot.label())),
            View::Orbit(c) => Some(Cell::Act(c)),
            View::Empty
            | View::SelectOp
            | View::SelectPad
            | View::SelectRoute
            | View::Prism { .. }
            | View::Legacy { .. }
            | View::Text { .. } => None,
        }
    }
}

/// FAMILY and WAVE, the tone page cells that are no plain param: to the
/// editor the tone's ON and WAVE, as they were before FAMILY folded ON
/// in. `None` for any other binding.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.describe.cell"))]
fn tone_cell(binding: SlotBinding, ctx: &SlotCtx, round: Round) -> Option<Option<Cell>> {
    let SlotBinding::Prism(cell @ (PrismCell::Family | PrismCell::Wave)) = binding else {
        return None;
    };
    let id = if cell == PrismCell::Family {
        ToneParams::ON
    } else {
        ToneParams::WAVE
    };
    let ToneSel::One(tone) = ctx.prism.sel else {
        return Some(None);
    };
    let addr = ParamAddr::new(BlockRef::PrismTone(tone), id);
    Some(addr.spec().and_then(|spec| {
        Some(Cell::Param {
            addr: EdAddr::shown(addr, round)?,
            label: spec.label,
            fmt: spec.fmt,
        })
    }))
}

/// Group `i`, in the order a page lists them.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.group_at")
)]
pub(super) fn group_at(mut i: usize) -> Option<Group> {
    if i == 0 {
        return Some(Group::Fixed);
    }
    i -= 1;
    if let Some(&k) = FilterKind::BUILT.get(i) {
        return Some(Group::Filter(k));
    }
    i -= FilterKind::BUILT.len();
    if let Some(&t) = FxType::LIST.get(i) {
        return Some(Group::Fx(t));
    }
    i -= FxType::LIST.len();
    if i < ENVS.len() * EnvSlot::ALL.len() {
        let slot = *EnvSlot::ALL.get(i / ENVS.len())?;
        return Some(Group::Env(slot, *ENVS.get(i % ENVS.len())?));
    }
    i -= ENVS.len() * EnvSlot::ALL.len();
    if i < LFOS.len() * LfoSlot::ALL.len() {
        let slot = *LfoSlot::ALL.get(i / LFOS.len())?;
        return Some(Group::Lfo(slot, *LFOS.get(i % LFOS.len())?));
    }
    i -= LFOS.len() * LfoSlot::ALL.len();
    if i < OPS.len() * Op::ALL.len() {
        let op = *Op::ALL.get(i / OPS.len())?;
        return Some(Group::Op(op, *OPS.get(i % OPS.len())?));
    }
    i -= OPS.len() * Op::ALL.len();
    if let Some(&m) = MODELS.get(i) {
        return Some(Group::Modal(m));
    }
    i -= MODELS.len();
    if let Some(&t) = TapeMachine::ALL.get(i) {
        return Some(Group::Tape(t));
    }
    i -= TapeMachine::ALL.len();
    if let Some(m) = PadMachine::from_index(i) {
        return Some(Group::Machine(m));
    }
    i -= PadMachine::ALL.len();
    if let Some(&r) = RouteId::ALL.get(i) {
        return Some(Group::Route(r));
    }
    i -= RouteId::ALL.len();
    let revs = reverb_panel::types_on_screen();
    if let Some(&t) = revs.get(i) {
        return Some(Group::Reverb(t));
    }
    i -= revs.len();
    if let Some(&sync) = DELAY_SYNCS.get(i) {
        return Some(Group::Delay(sync));
    }
    i -= DELAY_SYNCS.len();
    Tone::ALL.get(i).map(|&tone| Group::Tone(tone))
}
