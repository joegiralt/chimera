// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Mod matrix: routing state (cursor, amounts, sources, destinations), its
//! amount grid and the route readout (UI refresh spec § Page types, private #161).

use crate::addr::ParamAddr;
use crate::dsp::tape_engine::TapeMachine;
use crate::dsp::voice_fx::params::FxType;
use crate::mod_path::LABEL_LEN;
use crate::modulation::{FixedCol, SourceBits};
use crate::taps::{TapOp, TapRoutes};

mod grid;
mod labels;
mod state;

pub use grid::{CELL_W, cell_center, cell_origin, draw_grid, draw_readout, inert_dests};
pub use labels::{
    HEADER_MAX_W, block_name, block_tag, dest_label, dest_name, fit_header, fmt_amount,
    fmt_readout_dest, fmt_route_dest, fmt_route_effect, fmt_stats, fx_cell,
};
pub use state::{DELETE, PRIME, X_NOT, X_OP5, X_OP6, X_REACH};

/// Grid geometry (grid region 28..`GRID_BOTTOM`): destination labels
/// across, every source down (no vertical scroll), one amount cell per route.
/// A 12 px margin both sides: row labels at `MARGIN_X`, the last visible
/// cell ending at `SCREEN_W - MARGIN_X`.
pub const GRID_X: i32 = 52;
pub const GRID_COL_W: i32 = 36;
pub const GRID_TAG_Y: i32 = 38;
pub const GRID_NAME_Y: i32 = 47;
/// Top of the first row; a cell is inset `CELL_INSET` in its column and
/// centred in its row (`row_h`, `cell_h`).
pub const GRID_ROW0_Y: i32 = 50;
/// Eight rows' pitch.
pub const GRID_ROW_H: i32 = 17;
const CELL_INSET: i32 = 4;
pub const GRID_BOTTOM: i32 = 190;

/// Row pitch for `rows` display rows: they always fill `GRID_ROW0_Y` to
/// `GRID_BOTTOM` with no scroll, 14 for 10 and 11 for ALGO's 12.
pub const fn row_h(rows: usize) -> i32 {
    (GRID_BOTTOM - GRID_ROW0_Y) / if rows == 0 { 1 } else { rows as i32 }
}

/// A cell's height: 14 at 8 rows; at 14 px rows `CELL_INSET` leaves 10
/// (filter-types spec § 7); at 11 px, 9, which still holds a bold amount.
pub const fn cell_h(rows: usize) -> i32 {
    let h = row_h(rows);
    if h < 12 {
        h - 2
    } else if h < GRID_ROW_H {
        h - CELL_INSET
    } else {
        h - 3
    }
}

/// A cell's or row label's text baseline, from the cell's top.
pub const fn text_dy(rows: usize) -> i32 {
    cell_h(rows) / 2 + 3
}
/// The readout band below the grid (`GRID_BOTTOM`..cells bottom).
/// Readout: the route's names, then its amount and what it means.
pub const READOUT_Y: i32 = 206;
pub const AMOUNT_Y: i32 = 223;
pub const HINT_Y: i32 = 241;
pub const STATS_Y: i32 = 257;
/// Rows top to bottom as `ModSource` indices: envelopes, then LFOs, VELO,
/// NOTE (the mockup's grouping). Amounts and presence stay by source index.
pub const ROW_ORDER: [usize; MAX_SOURCES] = {
    use crate::modulation::ModSource as S;
    [
        S::Env1 as usize,
        S::Env2 as usize,
        S::Env3 as usize,
        S::Lfo1 as usize,
        S::Lfo2 as usize,
        S::Lfo3 as usize,
        S::Vel as usize,
        S::Note as usize,
        S::Wheel as usize,
        S::Press as usize,
        S::Timbre as usize,
    ]
};
const VISIBLE_COLS: usize = 5;

/// Max sources and destinations for the amounts grid (presence is a
/// `SourceBits`).
pub const MAX_SOURCES: usize = crate::modulation::MAX_MOD_SOURCES;
pub const MAX_DESTS: usize = crate::modulation::MAX_MOD_DESTS;
/// The permanent columns, before the registry's.
pub const FIXED_COLS: usize = FixedCol::ALL.len();
const _: () = assert!(
    FIXED_COLS + MAX_DESTS <= u32::BITS as usize,
    "inert_dests is a u32"
);

/// A grid column: one of the four permanent ones, or registry column `d`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Col {
    Fixed(FixedCol),
    Reg(usize),
}

/// What a display row shows: a matrix source (its `ModSource` index), or
/// on ALGO an operator's tap (spec § 7), whose cells are `TapRoutes`'.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowSource {
    Mod(usize),
    Tap(TapOp),
}

impl RowSource {
    /// The index the cell API takes: a source's, then the taps' after
    /// `MAX_SOURCES`.
    pub const fn index(self) -> usize {
        match self {
            RowSource::Mod(s) => s,
            RowSource::Tap(t) => MAX_SOURCES + t as usize,
        }
    }
}

impl From<crate::taps::Jack> for RowSource {
    fn from(j: crate::taps::Jack) -> Self {
        match j {
            crate::taps::Jack::Mod(s) => RowSource::Mod(s.index()),
            crate::taps::Jack::Tap(t) => RowSource::Tap(t),
        }
    }
}

/// A destination in the mod matrix — a primed param.
#[derive(Clone, Copy, Debug)]
pub struct ModDest {
    pub addr: ParamAddr,
    pub label: [u8; LABEL_LEN],
}

impl ModDest {
    /// Return the label as a &str (up to the first NUL byte).
    pub fn label_str(&self) -> &str {
        let end = self.label.iter().position(|&b| b == 0).unwrap_or(LABEL_LEN);
        core::str::from_utf8(&self.label[..end]).unwrap_or("???")
    }
}

/// A source row in the mod matrix.
#[derive(Clone, Copy, Debug)]
pub struct SourceRow {
    pub name: &'static str,
}

/// State for the mod matrix grid — cursor, scroll, mutable amounts, sources, and destinations.
#[derive(Clone, Debug)]
pub struct MatrixState {
    pub sel_row: usize,
    pub sel_col: usize,
    pub scroll_x: usize,
    /// Modulation amounts: [source][dest_idx], -127 to +127 (0 when absent).
    pub amounts: [[i8; MAX_DESTS]; MAX_SOURCES],
    /// Route presence, one bit per source, as ModState's.
    pub present: [SourceBits; MAX_DESTS],
    /// The permanent columns' amounts and presence, as ModState's.
    pub fixed: [[i8; FIXED_COLS]; MAX_SOURCES],
    pub fixed_present: [SourceBits; FIXED_COLS],
    /// The taps' cells, as the Sound's `TapRoutes`; rows only on ALGO.
    pub taps: TapRoutes,
    pub tap_rows: bool,
    /// Bumped on every amount, presence or column change: part of the
    /// dirty-region keys.
    pub rev: u16,
    /// Destination list, rebuilt from ModDestRegistry.
    pub dests: [Option<ModDest>; MAX_DESTS],
    pub num_dests: usize,
    /// Source list — built from mod matrix sub-pages.
    pub sources: [Option<SourceRow>; MAX_SOURCES],
    pub num_sources: usize,
    /// The edited Part's TAPE machine and FX type, `DestCtx::pack`ed: their
    /// labels name those columns. One byte: the budget counts them.
    ctx: u8,
}

/// What names a destination's cell beyond its spec: TAPE's machine and
/// the FX slot's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DestCtx {
    pub tape: TapeMachine,
    pub fx: FxType,
}

impl DestCtx {
    /// FX type in the high bits, the machine's code in the low three.
    fn pack(self) -> u8 {
        (self.fx as u8) << 3 | self.tape as u8
    }

    fn unpack(b: u8) -> Self {
        let tape = TapeMachine::ALL.into_iter().find(|&m| m as u8 == b & 7);
        let fx = FxType::LIST.into_iter().find(|&t| t as u8 == b >> 3);
        Self {
            tape: tape.unwrap_or(TapeMachine::Walk),
            fx: fx.unwrap_or(FxType::Off),
        }
    }

    pub const DEFAULT: DestCtx = DestCtx {
        tape: TapeMachine::Walk,
        fx: FxType::Off,
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addr::BlockRef;
    use crate::dsp::modal::{ModalParams, ResonatorMode};
    use crate::mod_path::ModDestRegistry;
    use crate::params::{EngineType, OutParams};
    use crate::preset::Sound;
    use crate::ui::view::dimmed;

    const MACROS: [crate::block::ParamId; 4] = [
        ModalParams::STRUCTURE,
        ModalParams::BRIGHT,
        ModalParams::DAMP,
        ModalParams::POS,
    ];

    #[test]
    fn bowed_dims_structure_and_its_column() {
        let modal = |id| ParamAddr::new(BlockRef::Modal, id);
        let mut s = Sound::init(EngineType::Modal);
        s.params.modal_mut().expect("a MODAL Sound").mode = ResonatorMode::Bowed;
        assert!(dimmed(modal(ModalParams::STRUCTURE), &s));
        for id in MACROS.into_iter().skip(1).chain([ModalParams::MODE]) {
            assert!(!dimmed(modal(id), &s), "{id:?}");
        }
        let space = ParamAddr::new(BlockRef::Out, OutParams::SEND3);
        assert!(!dimmed(space, &s));

        let mut reg = ModDestRegistry::new();
        reg.add(modal(ModalParams::STRUCTURE), *b"MDLSTRUC")
            .unwrap();
        reg.add(modal(ModalParams::DAMP), *b"MDLDAMP\0").unwrap();
        let mut m = MatrixState::new();
        m.rebuild_dests_from_registry(&reg);
        assert_eq!(
            inert_dests(&m, &s),
            0b1 << FIXED_COLS,
            "STRUCTURE, the first registry column"
        );
        s.params.modal_mut().expect("a MODAL Sound").mode = ResonatorMode::String;
        assert_eq!(inert_dests(&m, &s), 0);
    }
}
