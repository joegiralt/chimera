// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A page slot as it reads now (filter-routing spec § UI): params, the
//! filter kind's panel and route views resolve here against the
//! Sound, so pages, vizzes and encoders all read by address.

use crate::addr::{BlockRef, Op, ParamAddr};
use crate::block::ValFmt;
use crate::dsp::tape_engine::{TapeEngineParams as T, TapeMachine};
use crate::midi_map::Mappable;
use crate::orbit::scene::SceneRing;
use crate::params::OutParams;
use crate::ui::filter_panel::RouteView;
use crate::ui::glyph::FocusGlyph;
use crate::ui::hint::Hint;
use crate::ui::orbit::OrbitCell;

mod ctx;
mod hints;
mod notes;
mod resolve;
mod source;

pub use ctx::{EnvKind, LfoKind, Models, SlotCtx};
pub(crate) use hints::heads_hint;
use hints::{CHORUS_HINTS, MUTE_HINT, REV_HINTS};
pub use hints::{
    KEY_HINT, KIT_VARIETY, KIT_VARIETY_HINT, LEARN, LEARN_HINT, LEARN_SHORT, ONSET_HINT, PAD_HINT,
    PAD_NUMBERS, RANDOM_TARGET, ROLL_HINT, ROLL_KIT_HINT, ROUTE_FMT, TARGET_HINT, VARIETY,
    VARIETY_HINT, Words, cell_words, closed_words, mixer_hint,
};
pub use notes::{
    DELAY_GRAIN_ONLY, DELAY_NOTE, DELAY_TAPE_ONLY, DELAY_TIME, FADE_ASIDE, FADE_HOLD_ONLY,
    RETRIG_ONCE_ONLY, RETRIG_TRON_OFF, RULE_OFF, TUNING, WOW_AT_REST, XFADE_CAPPED,
    XFADE_LOOP_ONLY, XFADE_NO_SEAM, band_note, clash_note, delay_note, dimmed, groups_note,
    is_dimmed, kit_or_voices_note, matrix_hint, part_note, ratio_note, readout_word, tape_note,
    tape_routed, tonal_note, voices_note,
};
pub use resolve::{edits_pad, is_reverb_panel, shown_fmt, view};
pub use source::SourceState;

/// A slot, resolved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Empty,
    SelectOp,
    /// DRUM's PAD: the Part's selected pad.
    SelectPad,
    /// DRUM's ROUTE: the selected pad's route.
    SelectRoute,
    /// A tone page's own cell: bank 2's words (`ui::prism`).
    Prism {
        cell: crate::ui::prism::PrismCell,
        label: &'static str,
    },
    Legacy {
        label: &'static str,
        fmt: ValFmt,
    },
    /// A parameter; `dimmed` decides from the Sound whether it is inert.
    Param {
        addr: ParamAddr,
        label: &'static str,
        fmt: ValFmt,
        /// What the cell shows when `label` outruns its bar (ADR 0053).
        short: Option<&'static str>,
    },
    /// A matrix cell's amount (filter-types spec § 2): FM1, FM2, FM3, QM,
    /// ENV AMT, KEYBD.
    Route {
        route: RouteView,
        label: &'static str,
    },
    /// A fixed readout, dimmed and inert.
    Text {
        label: &'static str,
        text: &'static str,
    },
    /// One of ORBIT's own cells: its text is `orbit::draw::cell_text`.
    Orbit(OrbitCell),
    /// TAPE's SOURCE (`SourceState::text`).
    Source(SourceState),
}

impl View {
    pub fn label(&self) -> &'static str {
        match *self {
            View::Empty => "--",
            View::SelectOp => "OP",
            View::SelectPad => "PAD",
            View::SelectRoute => "ROUTE",
            View::Orbit(c) => c.label(),
            View::Source(_) => "SOURCE",
            View::Legacy { label, .. }
            | View::Param { label, .. }
            | View::Route { label, .. }
            | View::Text { label, .. }
            | View::Prism { label, .. } => label,
        }
    }

    /// The cell's short form: the spec's, for a param shown under its own
    /// label; a reverb panel word's own (`DENS`).
    pub fn short(&self) -> Option<&'static str> {
        match *self {
            View::Param { short, .. } => short,
            _ => None,
        }
    }

    pub fn fmt(&self) -> ValFmt {
        match *self {
            View::Empty | View::Text { .. } => ValFmt::Uni,
            // A readout, not a dial: no bar.
            View::Source(_) => ValFmt::Names(&[]),
            View::SelectOp => ValFmt::OneBased(Op::ALL.len() as u8 - 1),
            View::SelectPad => ValFmt::Names(&PAD_NUMBERS),
            View::SelectRoute => ROUTE_FMT,
            View::Prism { .. } => ValFmt::OneBased(4),
            View::Legacy { fmt, .. } | View::Param { fmt, .. } => fmt,
            View::Route { route, .. } => route.fmt(),
            View::Orbit(c) => c.fmt(),
        }
    }

    /// The focus glyph: the param's spec's, else ARC; SOURCE none, PAD
    /// its machine's icon.
    pub fn glyph(&self) -> FocusGlyph {
        match self {
            View::Source(_) => return FocusGlyph::None,
            // The pad's machine, large.
            View::SelectPad => return FocusGlyph::Drum,
            // ALL's value is the shared step, read on the cells' bars.
            View::Prism {
                cell: crate::ui::prism::PrismCell::All(..),
                ..
            } => return FocusGlyph::None,
            _ => {}
        }
        self.addr()
            .and_then(|a| a.spec())
            .map_or(FocusGlyph::Arc, |s| s.glyph)
    }

    /// A value a push can set or fine-tune (ADR 0140).
    pub fn pushes(&self) -> bool {
        matches!(self, View::Param { .. } | View::Route { .. })
    }

    pub fn addr(&self) -> Option<ParamAddr> {
        match *self {
            View::Param { addr, .. } => Some(addr),
            _ => None,
        }
    }

    /// The gesture hint a param's focus band shows (ADR 0086): MUTE's
    /// MIX + B*n*, which mutes any ring from anywhere in ORBIT. ORBIT's
    /// own cells give theirs through their focus. A route view's: MIX +
    /// MINUS deletes its route. A mappable param's adds MIX + SEQ's learn.
    pub fn hint(&self, ctx: &SlotCtx) -> Hint {
        self.words(ctx).hint()
    }

    /// `hint`'s words by kind (ADR 0279): the fine turn and the mixer's
    /// PART jump join the plain, the mapped and the pad's.
    pub fn words(&self, ctx: &SlotCtx) -> Words {
        match self {
            View::Route { .. } => return Words::Own(crate::ui::mod_grid::DELETE),
            View::SelectPad | View::SelectRoute => return Words::Pad,
            View::Prism { .. } => return tone_words(ctx),
            View::Source(_) => return ctx.heads.map_or(Words::Plain, Words::Own),
            _ => {}
        }
        match self.addr() {
            Some(hints::VARIETY) => Words::Own(VARIETY_HINT),
            Some(hints::KIT_VARIETY) => Words::Own(KIT_VARIETY_HINT),
            // Every cell of a pad's pages steps the pad.
            Some(a) if a.block.is_pad() => Words::Pad,
            // Every cell of a tone's pages steps the tone.
            Some(addr) if addr.block.is_tone() => tone_words(ctx),
            Some(ParamAddr {
                block: BlockRef::Out,
                param,
            }) if param == OutParams::SEND3 => Words::Own(REV_HINTS[ctx.rev.index()]),
            Some(ParamAddr {
                block: BlockRef::Out,
                param,
            }) if param == OutParams::SEND1 => Words::Own(CHORUS_HINTS[ctx.chorus as usize]),
            Some(a) if matches!(a.block, BlockRef::OrbitRing(_)) && a.param == SceneRing::MUTE => {
                Words::Own(MUTE_HINT)
            }
            // MIX + turn snaps to an onset only on a held source
            // (`turn_window`); elsewhere it is the plain snap.
            Some(a)
                if a.block == BlockRef::TapeEngine
                    && matches!(a.param, T::START | T::END)
                    && matches!(ctx.src, SourceState::Held { .. }) =>
            {
                Words::Own(ONSET_HINT)
            }
            Some(a)
                if a.block == BlockRef::TapeEngine
                    && a.param == T::POSITION
                    && ctx.tape == TapeMachine::Scrub
                    && ctx.keys_place =>
            {
                Words::Own(KEY_HINT)
            }
            Some(hints::RANDOM_TARGET) => Words::Own(TARGET_HINT),
            Some(addr) if addr.block == BlockRef::Random && ctx.drum => Words::Own(ROLL_KIT_HINT),
            Some(a) if a.block == BlockRef::Random => Words::Own(ROLL_HINT),
            Some(a) if cfg!(feature = "midi-map") && Mappable::new(a).is_some() => Words::Learn,
            _ => Words::Plain,
        }
    }
}

/// A tone page's cell's words: bank 2's (`ui::prism`); closed, none.
fn tone_words(ctx: &SlotCtx) -> Words {
    crate::bank2::prism::hint(ctx).map_or(Words::Plain, Words::Own)
}
