// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::View;
use super::ctx::{EnvKind, SlotCtx};
use super::notes::{DELAY_NOTE, DELAY_TIME};
use crate::addr::{BlockRef, ParamAddr};
use crate::block::ValFmt;
use crate::dsp::delay::{DELAY_SPECS, DelaySync};
use crate::dsp::drum::laws::knob_spec;
use crate::dsp::drum::params::PadParams;
use crate::dsp::drum::sound::PadFilter;
use crate::dsp::drum::types::{Knob, PadMachine};
use crate::dsp::modal::{self};
use crate::dsp::reverb::ReverbParams;
use crate::dsp::tape_engine::machine;
use crate::params::{EnvParams, FilterParams};
use crate::ui::block_def::{BlockDef, MachineSlot, SlotBinding};
use crate::ui::filter_panel::{self, PanelKnob, PanelTarget};
use crate::ui::fx_panel;
use crate::ui::mod_panel::{self, PanelSlot};
use crate::ui::op_page;
use crate::ui::reverb_panel;

fn param(addr: ParamAddr, label: &'static str, fmt: ValFmt) -> View {
    let short = addr
        .spec()
        .filter(|s| s.label == label)
        .and_then(|s| s.short);
    View::Param {
        addr,
        label,
        fmt,
        short,
    }
}

/// `addr`'s format under `ctx`: MODE names its kind's own modes; a TAPE
/// cell reads its engine law's unit, bank 2's (`walk::tape_fmt_in`; a
/// closed door, the spec's).
fn fmt_of(addr: ParamAddr, fmt: ValFmt, ctx: &SlotCtx) -> ValFmt {
    match (addr.block, addr.param) {
        (BlockRef::Filter, FilterParams::MODE) => ValFmt::Names(ctx.kind.mode_labels()),
        (BlockRef::PadFilter, FilterParams::MODE) => ValFmt::Names(ctx.pad_kind.mode_labels()),
        (BlockRef::TapeEngine, id) => crate::bank2::ui_door(|u| u.tape_fmt(id, ctx.tape, ctx.once))
            .flatten()
            .unwrap_or(fmt),
        _ => fmt,
    }
}

/// Slot `i` of `def` as it reads under `ctx`.
pub fn view(def: &BlockDef, i: usize, ctx: &SlotCtx) -> View {
    let Some(slot) = def.params.get(i) else {
        return View::Empty;
    };
    match slot.binding {
        SlotBinding::Empty => View::Empty,
        // ORBIT's pages draw and turn their own cells.
        SlotBinding::Orbit(c) => View::Orbit(c),
        SlotBinding::SelectOp => View::SelectOp,
        SlotBinding::SelectPad => View::SelectPad,
        SlotBinding::SelectRoute => View::SelectRoute,
        SlotBinding::Prism(cell) => View::Prism {
            cell,
            label: slot.label(),
        },
        SlotBinding::Legacy(fmt) => View::Legacy {
            label: slot.label(),
            fmt: *fmt,
        },
        SlotBinding::Param(addr) if reads_type_b(addr, ctx) => View::Text {
            label: slot.label(),
            text: "TYPE B",
        },
        // The delay's TIME under SYNC is its note (ADR 0302): the slot
        // keeps its label and place.
        SlotBinding::Param(addr) if ctx.delay_sync == DelaySync::Sync && addr == DELAY_TIME => {
            param(DELAY_NOTE, slot.label(), DELAY_SPECS[13].fmt)
        }
        SlotBinding::Param(addr) => param(addr, slot.label(), fmt_of(addr, slot.format(), ctx)),
        SlotBinding::SelectedOp(id) => param(
            ParamAddr::new(BlockRef::AlgoOp(ctx.sel_op), id),
            slot.label(),
            slot.format(),
        ),
        SlotBinding::SelectedRing(id) => param(
            ParamAddr::new(BlockRef::OrbitRing(ctx.ring), id),
            slot.label(),
            slot.format(),
        ),
        SlotBinding::SelectedRoute(id) => param(
            ParamAddr::new(BlockRef::PadRoute(ctx.route), id),
            slot.label(),
            slot.format(),
        ),
        SlotBinding::SelectedTone(id, half) => match ctx.prism.sel {
            crate::ui::prism::ToneSel::One(tone) => param(
                ParamAddr::new(half.block(tone), id),
                slot.label(),
                slot.format(),
            ),
            crate::ui::prism::ToneSel::All => View::Prism {
                cell: crate::ui::prism::PrismCell::All(id, half),
                label: slot.label(),
            },
        },
        SlotBinding::PadFilterPanel(k) => match filter_panel::knob(ctx.pad_kind, k) {
            Some(&PanelKnob {
                target: PanelTarget::Filter(id),
                label,
            }) if PadFilter::IDS.contains(&id) => {
                filter_cell(ParamAddr::new(BlockRef::PadFilter, id), label, ctx)
            }
            _ => View::Empty,
        },
        SlotBinding::FilterPanel(k) => match filter_panel::knob(ctx.kind, k) {
            None => View::Empty,
            Some(&PanelKnob { target, label }) => match target {
                // FLT › MOD's SEM OUTPUT on a DRUM Part: the pad's MODE
                // (the Sound's is masked there).
                PanelTarget::Filter(id) => {
                    let block = match ctx.drum && PadFilter::IDS.contains(&id) {
                        true => BlockRef::PadFilter,
                        false => BlockRef::Filter,
                    };
                    filter_cell(ParamAddr::new(block, id), label, ctx)
                }
                PanelTarget::Route(_) | PanelTarget::Keybd | PanelTarget::JackAmount(_) => {
                    match target.route() {
                        Some(route) => View::Route { route, label },
                        None => View::Empty,
                    }
                }
            },
        },
        // OFF has no pots: dashes.
        SlotBinding::FxPanel(k) => match fx_panel::cells(ctx.fx).and_then(|c| c.get(k as usize)) {
            Some(c) => View::Param {
                addr: ParamAddr::new(BlockRef::VoiceFx, c.id),
                label: c.label,
                fmt: c.fmt,
                short: Some(c.short),
            },
            None => View::Empty,
        },
        SlotBinding::EnvPanel(s, k) => panel_view(
            mod_panel::env_panel(ctx.envs[s.index()]),
            k,
            BlockRef::Env(s),
        ),
        SlotBinding::LfoPanel(s, k) => panel_view(
            mod_panel::lfo_panel(ctx.lfos[s.index()]),
            k,
            BlockRef::Lfo(s),
        ),
        SlotBinding::ModalPanel(page, k) => {
            match modal::page_cells(page, ctx.model).get(k as usize) {
                Some(&Some(id)) => {
                    let addr = ParamAddr::new(BlockRef::Modal, id);
                    addr.spec()
                        .map_or(View::Empty, |s| param(addr, s.label, s.fmt))
                }
                _ => View::Empty,
            }
        }
        SlotBinding::OpPanel(op, k) => {
            match op_page::page_cells(ctx.op_kinds[op.index()]).get(usize::from(k)) {
                Some(&Some((id, label))) => {
                    let addr = ParamAddr::new(BlockRef::AlgoOp(op), id);
                    addr.spec()
                        .map_or(View::Empty, |s| param(addr, label, s.fmt))
                }
                _ => View::Empty,
            }
        }
        SlotBinding::Machine(at) => machine_view(at, ctx),
        SlotBinding::Knob(k) => knob_view(k, ctx),
        SlotBinding::Source => View::Source(ctx.src),
        SlotBinding::ReverbPanel(page, k) => match reverb_panel::knob(ctx.rev, page, k) {
            Some(c) => {
                let addr = ParamAddr::new(BlockRef::Reverb, c.id);
                let fmt = addr.spec().map_or(ValFmt::Uni, |s| s.fmt);
                let label = if ctx.plate && c.id == ReverbParams::SIZE {
                    reverb_panel::PLATE
                } else {
                    c.label
                };
                // A panel word's own short (`DENS`) over the spec's.
                match (param(addr, label, fmt), c.short) {
                    (
                        View::Param {
                            addr, label, fmt, ..
                        },
                        Some(s),
                    ) => View::Param {
                        addr,
                        label,
                        fmt,
                        short: Some(s),
                    },
                    (v, _) => v,
                }
            }
            None => View::Empty,
        },
    }
}

/// A filter panel's cell on `addr`, the Sound's or the pad's, in the
/// panel's word.
fn filter_cell(addr: ParamAddr, label: &'static str, ctx: &SlotCtx) -> View {
    let fmt = addr.spec().map_or(ValFmt::Uni, |s| s.fmt);
    param(addr, label, fmt_of(addr, fmt, ctx))
}

/// `def` edits the selected pad with slot `focus` touched: a pad's page,
/// or a pad cell on a Part's page (FLT › MOD's SEM OUTPUT on DRUM). The
/// header names the pad there, and MIX + MINUS / PLUS steps it.
pub fn edits_pad(def: &BlockDef, focus: usize, ctx: &SlotCtx) -> bool {
    def.edits_pad()
        || view(def, focus, ctx)
            .addr()
            .is_some_and(|a| a.block.is_pad())
}

/// A TAPE cell on the Sound's machine, labelled its way: DECK's after
/// MODEL or the model page's after TAPE, AGE and WOW (ADR 0178). A
/// machine lists only what it reads, so a cell past its list is empty.
fn machine_view(at: MachineSlot, ctx: &SlotCtx) -> View {
    let k = machine::machine(ctx.tape);
    let cells = match at {
        MachineSlot::Deck(_) => k.deck,
        MachineSlot::Page(_) => k.cells,
    };
    let (MachineSlot::Deck(i) | MachineSlot::Page(i)) = at;
    let Some(cell) = cells.get(usize::from(i)) else {
        return View::Empty;
    };
    let (id, label) = (cell.id, cell.label);
    let addr = ParamAddr::new(BlockRef::TapeEngine, id);
    let Some(spec) = addr.spec() else {
        return View::Empty;
    };
    param(addr, label, fmt_of(addr, spec.fmt, ctx))
}

/// A DRUM knob on the selected pad's machine, labelled and read its way;
/// empty where the machine has no such knob.
fn knob_view(k: Knob, ctx: &SlotCtx) -> View {
    let Some(PadMachine::Machine(m)) = ctx.pad else {
        return View::Empty;
    };
    match knob_spec(m, k) {
        Some(s) => View::Param {
            addr: ParamAddr::new(BlockRef::Pad, PadParams::knob(k)),
            label: s.label,
            fmt: ValFmt::Knob(m, k),
            short: Some(s.short),
        },
        None => View::Empty,
    }
}

/// Whether slot `i` of `def` is a reverb panel cell: its text and step
/// are the TYPE's (`reverb_panel`).
pub fn is_reverb_panel(def: &BlockDef, i: usize) -> bool {
    matches!(
        def.params.get(i).map(|s| s.binding),
        Some(SlotBinding::ReverbPanel(..))
    )
}

/// SPD: a type-B slot's SPEED and HOLD read TYPE B, not a value (spec §
/// UI): no format, on the page or the host.
fn reads_type_b(addr: ParamAddr, ctx: &SlotCtx) -> bool {
    match addr.block {
        BlockRef::Env(s) => {
            matches!(addr.param, EnvParams::SPEED | EnvParams::HOLD_POS)
                && matches!(ctx.envs[s.index()], EnvKind::B(_))
        }
        _ => false,
    }
}

/// The format `addr` reads in under `ctx`: its modulator panel's cell for
/// an ENV or LFO param on that kind's page, else its spec's (a filter MODE
/// by KIND). One source for the pages and the host's `factory-sounds fmt`.
pub fn shown_fmt(addr: ParamAddr, ctx: &SlotCtx) -> Option<ValFmt> {
    if reads_type_b(addr, ctx) {
        return None;
    }
    let panel = match addr.block {
        BlockRef::Env(s) => Some(mod_panel::env_panel(ctx.envs[s.index()])),
        BlockRef::Lfo(s) => Some(mod_panel::lfo_panel(ctx.lfos[s.index()])),
        _ => None,
    };
    let cell = panel.and_then(|p| {
        p.slots.iter().flatten().find_map(|c| match *c {
            PanelSlot::Param { id, fmt, .. } if id == addr.param => Some(fmt),
            _ => None,
        })
    });
    cell.or_else(|| addr.spec().map(|s| fmt_of(addr, s.fmt, ctx)))
}

/// Cell `k` of a modulator panel, its params in `block`.
fn panel_view(panel: &mod_panel::ModPanel, k: u8, block: BlockRef) -> View {
    match panel.slots[k as usize] {
        None => View::Empty,
        Some(PanelSlot::Param { id, label, fmt }) => param(ParamAddr::new(block, id), label, fmt),
        Some(PanelSlot::Fixed { label, text }) => View::Text { label, text },
    }
}
