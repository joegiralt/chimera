// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Which tone the pages edit: A to D, or ALL; TONE's turn and MIX +
//! MINUS / PLUS's step.

use super::all::{self, AllShift};
use super::copy::{self, Carry, CarryAct, ToneKeys};
use super::hints::{ALL_AT, DASH, TONE, TONE_NAMES};
use super::picture::common::{push_char, push_number};
use super::{CellWords, PrismCell};
use crate::addr::BlockRead;
use crate::addr::Tone;
use crate::ui::UiState;
use crate::ui::fmt::FmtBuf;
use crate::ui::view::SlotCtx;
use chimera_hal::{ButtonState, Controls};
use core::fmt::Write;

/// The tone the pages edit: one, or every tone at once.
#[derive(Clone, Copy, Debug, Eq)]
pub enum ToneSel {
    One(Tone),
    All,
}

impl ToneSel {
    /// A to D, then ALL: TONE's order.
    pub const ORDER: [ToneSel; 5] = [
        ToneSel::One(Tone::A),
        ToneSel::One(Tone::B),
        ToneSel::One(Tone::C),
        ToneSel::One(Tone::D),
        ToneSel::All,
    ];

    /// Its place in `ORDER`. Inlined: bank 1 compares selections.
    #[inline(always)]
    pub const fn index(self) -> usize {
        match self {
            ToneSel::One(tone) => tone.index(),
            ToneSel::All => 4,
        }
    }

    /// MIX + PLUS: the next, ALL wrapping to A.
    pub const fn next(self) -> ToneSel {
        match self {
            ToneSel::One(Tone::D) => ToneSel::All,
            ToneSel::One(tone) => ToneSel::One(tone.next()),
            ToneSel::All => ToneSel::One(Tone::A),
        }
    }

    /// MIX + MINUS: the one before, A wrapping to ALL.
    pub const fn prev(self) -> ToneSel {
        match self {
            ToneSel::One(Tone::A) => ToneSel::All,
            ToneSel::One(tone) => ToneSel::One(tone.prev()),
            ToneSel::All => ToneSel::One(Tone::D),
        }
    }

    /// TONE's turn by `delta` detents, held at A and at ALL.
    pub fn nudged(self, delta: i8) -> ToneSel {
        let at = i16::try_from(self.index()).unwrap_or(0) + i16::from(delta);
        let at = usize::try_from(at.max(0)).unwrap_or(0);
        Self::ORDER.get(at).copied().unwrap_or(ToneSel::All)
    }

    /// The one tone, if it is one.
    pub const fn tone(self) -> Option<Tone> {
        match self {
            ToneSel::One(tone) => Some(tone),
            ToneSel::All => None,
        }
    }

    /// Its word: `A` to `D`, or `ALL`.
    pub fn letter(self) -> &'static str {
        TONE_NAMES.get(self.index()).copied().unwrap_or_default()
    }
}

/// One byte's compare: bank 1's contexts hold a selection.
impl PartialEq for ToneSel {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.index() == other.index()
    }
}

/// The tone pages' UI state: never saved, as the operator's selection.
#[derive(Clone, Copy, Debug, Eq)]
pub struct PrismUi {
    pub sel: ToneSel,
    /// What ALL's cells have moved on this page.
    pub all: AllShift,
    /// The Sound ALL's steps were counted on, its stamp's low half
    /// (`all::check`): it fits the struct's padding, so bank 1's
    /// `UiState` keeps its layout.
    pub all_on: u16,
    /// A tone being copied (`copy`).
    pub carry: Carry,
}

/// The selection is the pages' identity: an ALL turn re-seeds nothing.
impl PartialEq for PrismUi {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.sel == other.sel
    }
}

impl PrismUi {
    /// Tone A, at rest.
    pub const NEW: PrismUi = PrismUi {
        sel: ToneSel::One(Tone::A),
        all: AllShift::NEW,
        all_on: 0,
        carry: Carry::Idle,
    };

    /// What the cells read of it (`SlotCtx::prism`). Inline: bank 1
    /// builds the context.
    #[inline(always)]
    pub const fn view(&self) -> PrismView {
        PrismView {
            sel: self.sel,
            all: self.all,
            carrying: self.carry.carrying(),
        }
    }
}

/// The tone UI as a page's cells read it: the selection, ALL's steps
/// and the tone a carry holds. Not the carry's guard and clock, which
/// only the keys read: every context copy stays that much shorter.
#[derive(Clone, Copy, Debug, Eq)]
pub struct PrismView {
    pub sel: ToneSel,
    pub all: AllShift,
    pub carrying: Option<Tone>,
}

/// As `PrismUi`'s: the selection is the identity.
impl PartialEq for PrismView {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.sel == other.sel
    }
}

impl PrismView {
    /// Tone A, at rest.
    pub const NEW: PrismView = PrismUi::NEW.view();
}

/// `cell`'s words under `ctx` on `sound`.
pub(super) fn words(cell: PrismCell, ctx: &SlotCtx, sound: &dyn BlockRead) -> CellWords {
    let (mut label, mut value) = (FmtBuf::new(), FmtBuf::new());
    let level = match cell {
        PrismCell::Family | PrismCell::Wave => return super::family::words(cell, ctx, sound),
        PrismCell::Tone => {
            label.write_str(TONE).ok();
            value.write_str(ctx.prism.sel.letter()).ok();
            let at = u8::try_from(ctx.prism.sel.index()).unwrap_or(0);
            f32::from(at) / 4.0
        }
        PrismCell::All(id, half) => {
            let spec = crate::block::find_spec(half.block(Tone::A).specs(), id);
            label.write_str(ALL_AT).ok();
            label.write_str(spec.map_or("", |spec| spec.label)).ok();
            let moves = spec.is_some_and(all::shiftable)
                && Tone::ALL.iter().any(|&tone| all::is_on(sound, tone));
            if moves {
                let steps = ctx.prism.all.steps(id, half);
                if steps >= 0 {
                    push_char(&mut value, '+');
                }
                push_number(&mut value, i32::from(steps));
            } else {
                value.write_str(DASH).ok();
            }
            0.0
        }
    };
    CellWords {
        label,
        value,
        level,
    }
}

/// Selects `sel`: its cells start at its own values, as a new pad's do.
fn select(ui: &mut UiState, sel: ToneSel) {
    if ui.prism.sel == sel {
        return;
    }
    ui.prism.sel = sel;
    ui.prism.all = AllShift::NEW;
    ui.snap_display();
}

/// A turn of `delta` on `cell`: TONE's stops at A and at ALL.
pub(super) fn turn(ui: &mut UiState, cell: PrismCell, delta: i8) -> bool {
    match cell {
        PrismCell::Tone => select(ui, ui.prism.sel.nudged(delta)),
        PrismCell::All(id, half) => all::turn(ui, half, id, delta),
        PrismCell::Family | PrismCell::Wave => super::family::turn(ui, cell, delta),
    }
    true
}

/// MIX + MINUS / PLUS on a tone page steps the tone, wrapping; held, it
/// carries the tone it left onto another (`copy`). Whether bank 2 took
/// the keys.
pub(super) fn keys(ui: &mut UiState, controls: &dyn Controls) -> bool {
    copy::check(ui);
    all::check(ui);
    let keys = ToneKeys::read(controls);
    let guard = copy::guard_of(ui);
    match copy::on_keys(&mut ui.prism, keys, guard) {
        CarryAct::Step(sel) => select(ui, sel),
        CarryAct::Copy { from, to } => copy::copy_tone(ui, from, to),
        CarryAct::None | CarryAct::Cancel => {}
    }
    keys.mix == ButtonState::Pressed || keys.mix == ButtonState::Held
}
