// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM's tone pages (PRISM pictures plan): which tone they edit, its
//! cells' words and turns, and MIX + MINUS / PLUS's step. Bank 2's:
//! `bank2.x` links this module in its `prism_ui` group, and bank 1 asks
//! through one entry of the UI door (`notes::Ask::Prism`); closed, the
//! stubs in `bank2::prism` answer nothing. Bank 1 matches only the outer
//! `View::Prism` and `SlotBinding::Prism`, so a new cell adds no arm there.

pub mod colour;
pub mod hints;
pub mod picture;
pub mod select;

pub use select::{PrismUi, ToneSel};

use crate::addr::BlockRead;
use crate::block::ParamId;
use crate::ui::UiState;
use crate::ui::animation::AnimatedValue;
use crate::ui::block_def::Half;
use crate::ui::fmt::FmtBuf;
use crate::ui::hint::Hint;
use crate::ui::renderer::Frame;
use crate::ui::tape_strip::Paint;
use crate::ui::view::SlotCtx;
use chimera_hal::Controls;

/// A tone page's cell that is no plain param of one tone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrismCell {
    /// TONE: which tone the pages edit, A to D or ALL.
    Tone,
    /// A param of every tone at once: ALL selected.
    All(ParamId, Half),
}

/// What a `PrismCell` reads: the focus band's label, its value as the
/// cell and the band show it, and where its knob stands (0..1, which the
/// display glides to).
pub struct CellWords {
    pub label: FmtBuf,
    pub value: FmtBuf,
    pub level: f32,
}

/// What bank 1 asks through `notes::Ask::Prism`, each with its answer's
/// slot.
pub enum Ask<'a> {
    /// A `PrismCell`'s words on the Sound's blocks `sound`.
    Words {
        cell: PrismCell,
        ctx: &'a SlotCtx,
        sound: &'a dyn BlockRead,
        out: &'a mut Option<CellWords>,
    },
    /// The band's hint on a tone page's cell.
    Hint {
        ctx: &'a SlotCtx,
        out: &'a mut Option<Hint>,
    },
    /// Picture `picture` of `frame`, its cells at `anim`, onto `on` when
    /// given; its redraw key into `out`.
    Band {
        on: Option<&'a mut dyn Paint>,
        frame: &'a Frame<'a>,
        anim: &'a [crate::ui::animation::AnimatedValue; 6],
        picture: picture::PrismPicture,
        out: &'a mut u32,
    },
    /// A turn of `delta` on `cell`; `out` set when it was taken.
    Turn {
        ui: &'a mut UiState,
        cell: PrismCell,
        delta: i8,
        out: &'a mut bool,
    },
    /// The keys on a tone page this frame: MIX + MINUS / PLUS; `out` set
    /// when they were taken.
    Keys {
        ui: &'a mut UiState,
        controls: &'a dyn Controls,
        out: &'a mut bool,
    },
}

/// `notes::Ask::Prism`'s entry.
pub(crate) fn ask_in(a: Ask<'_>) {
    match a {
        Ask::Words {
            cell,
            ctx,
            sound,
            out,
        } => *out = Some(select::words(cell, ctx, sound)),
        Ask::Hint { ctx, out } => *out = Some(hints::band(ctx)),
        Ask::Band {
            on,
            frame,
            anim,
            picture,
            out,
        } => {
            *out = picture::band(
                on,
                frame,
                &anim.each_ref().map(AnimatedValue::current),
                picture,
            )
        }
        Ask::Turn {
            ui,
            cell,
            delta,
            out,
        } => *out = select::turn(ui, cell, delta),
        Ask::Keys { ui, controls, out } => *out = select::keys(ui, controls),
    }
}
