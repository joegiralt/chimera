// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::clampf;

use super::{
    Col, DestCtx, FIXED_COLS, MAX_DESTS, MAX_SOURCES, MatrixState, ModDest, ROW_ORDER, RowSource,
    SourceRow, VISIBLE_COLS,
};
use crate::addr::ParamAddr;
use crate::dsp::tape_engine::TapeMachine;
use crate::dsp::voice_fx::params::FxType;
use crate::mod_path::LABEL_LEN;
use crate::modulation::{FixedCol, ModState, SourceBits};
use crate::preset::Sound;
use crate::taps::{TapOp, TapRoutes};
use crate::ui::hint::{Gesture, Hint};

impl MatrixState {
    pub fn new() -> Self {
        let state = Self {
            sel_row: 0,
            sel_col: 0,
            scroll_x: 0,
            amounts: [[0; MAX_DESTS]; MAX_SOURCES],
            present: [0; MAX_DESTS],
            fixed: [[0; FIXED_COLS]; MAX_SOURCES],
            fixed_present: [0; FIXED_COLS],
            taps: TapRoutes::default(),
            tap_rows: false,
            rev: 0,
            dests: [None; MAX_DESTS],
            num_dests: 0,
            sources: [None; MAX_SOURCES],
            num_sources: 0,
            ctx: DestCtx::DEFAULT.pack(),
        };
        // Matrix starts empty — no destinations enabled, no amounts set.
        // Users enable params with MIX+Plus on block pages, set amounts in grid.
        state
    }

    /// What names the columns now.
    pub fn ctx(&self) -> DestCtx {
        DestCtx::unpack(self.ctx)
    }

    /// The edited Part's machine; a change redraws the headers.
    pub fn set_tape(&mut self, m: TapeMachine) {
        self.set_ctx(DestCtx {
            tape: m,
            ..self.ctx()
        });
    }

    /// The edited Part's FX type; a change redraws the headers.
    pub fn set_fx(&mut self, t: FxType) {
        self.set_ctx(DestCtx {
            fx: t,
            ..self.ctx()
        });
    }

    fn set_ctx(&mut self, c: DestCtx) {
        if self.ctx != c.pack() {
            self.ctx = c.pack();
            self.bump();
        }
    }

    /// Rebuild the source rows from the chain's `mod_sources`.
    /// Call this when the chain changes or at init.
    pub fn rebuild_sources(&mut self, names: &[&'static str]) {
        self.num_sources = 0;
        for &name in names {
            if self.num_sources < MAX_SOURCES {
                self.sources[self.num_sources] = Some(SourceRow { name });
                self.num_sources += 1;
            }
        }
    }

    /// Rebuild the destination list from a ModDestRegistry.
    pub fn rebuild_dests_from_registry(&mut self, registry: &crate::mod_path::ModDestRegistry) {
        self.num_dests = 0;
        for i in 0..registry.len() {
            if let Some(entry) = registry.get(i)
                && self.num_dests < MAX_DESTS
            {
                self.dests[self.num_dests] = Some(ModDest {
                    addr: entry.addr,
                    label: entry.label,
                });
                self.num_dests += 1;
            }
        }
        self.bump();
    }

    /// Amounts from a Part's `ModState`, matched by destination address
    /// (0 for a destination it does not route). Call after
    /// `rebuild_sources` and `rebuild_dests_from_registry`.
    pub fn load_amounts(&mut self, mod_state: &crate::modulation::ModState) {
        self.amounts = [[0; MAX_DESTS]; MAX_SOURCES];
        self.present = [0; MAX_DESTS];
        for c in FixedCol::ALL {
            for si in 0..self.num_sources {
                self.fixed[si][c.index()] = mod_state.fixed_amount(si, c);
            }
            self.fixed_present[c.index()] = mod_state.fixed_present(c);
        }
        for di in 0..self.num_dests {
            let Some(dest) = self.dests[di] else { continue };
            let Some(d) = mod_state.find(dest.addr) else {
                continue;
            };
            for si in 0..self.num_sources {
                self.amounts[si][di] = mod_state.amount(si, d);
            }
            self.present[di] = mod_state.present(d);
        }
        self.bump();
    }

    /// Everything from `s`: its chain's sources, its registry's columns,
    /// its routes and, on ALGO, its tap rows. The cursor is not clamped.
    pub fn load_sound(&mut self, s: &Sound) {
        self.rebuild_sources(crate::ui::nav::chain_def_for(s.engine()).mod_sources);
        self.rebuild_dests_from_registry(&s.dest_registry);
        self.load_amounts(&s.mod_state);
        self.tap_rows = s.engine() == crate::params::EngineType::Algo;
        self.load_taps(&s.params.taps);
    }

    pub fn load_taps(&mut self, t: &TapRoutes) {
        self.taps = *t;
        self.bump();
    }

    /// The tap cells into the Sound's `TapRoutes`.
    pub fn sync_taps(&self, t: &mut TapRoutes) {
        *t = self.taps;
    }

    /// Display rows: the sources, then OP5 and OP6 on ALGO.
    pub fn rows(&self) -> usize {
        self.num_sources + if self.tap_rows { TapOp::ALL.len() } else { 0 }
    }

    /// The tap at cell-API index `src`, if this matrix has its row.
    fn tap_of(&self, src: usize) -> Option<TapOp> {
        src.checked_sub(MAX_SOURCES)
            .and_then(|i| TapOp::ALL.get(i).copied())
            .filter(|_| self.tap_rows)
    }

    /// An impossible patch: a tap row's cell outside the four fixed
    /// columns. It takes no amount.
    pub fn is_x(&self, row: usize, col: usize) -> bool {
        matches!(self.row_source(row), RowSource::Tap(_)) && matches!(self.col(col), Col::Reg(_))
    }

    fn bump(&mut self) {
        self.rev = self.rev.wrapping_add(1);
    }

    /// What display row `row` shows: `ROW_ORDER` over the sources this
    /// matrix has, then on ALGO OP5 and OP6.
    pub fn row_source(&self, row: usize) -> RowSource {
        if let Some(t) = row
            .checked_sub(self.num_sources)
            .and_then(|i| TapOp::ALL.get(i))
            .filter(|_| self.tap_rows)
        {
            return RowSource::Tap(*t);
        }
        RowSource::Mod(
            ROW_ORDER
                .iter()
                .copied()
                .filter(|&s| s < self.num_sources)
                .nth(row)
                .unwrap_or(row),
        )
    }

    /// The cell-API index of the row under the cursor.
    pub fn sel_source(&self) -> usize {
        self.row_source(self.sel_row).index()
    }

    /// Get the amount at the current cursor position.
    pub fn current_amount(&self) -> i8 {
        self.amount(self.sel_source(), self.sel_col)
    }

    /// Every column: the four fixed, then the registry's.
    pub fn num_cols(&self) -> usize {
        FIXED_COLS + self.num_dests
    }

    /// What grid column `c` is (`c < FIXED_COLS` is fixed).
    pub fn col(&self, c: usize) -> Col {
        match FixedCol::ALL.get(c) {
            Some(&f) => Col::Fixed(f),
            None => Col::Reg(c - FIXED_COLS),
        }
    }

    /// Column `c`'s destination; `None` past the last column.
    pub fn col_dest(&self, c: usize) -> Option<ModDest> {
        match self.col(c) {
            Col::Fixed(f) => {
                let mut label = [0; LABEL_LEN];
                label[..f.tag().len()].copy_from_slice(f.tag().as_bytes());
                Some(ModDest {
                    addr: f.addr(),
                    label,
                })
            }
            Col::Reg(d) => self
                .dests
                .get(d)
                .copied()
                .flatten()
                .filter(|_| d < self.num_dests),
        }
    }

    /// The amount in cell (`row`, `c`), 0 when absent or out of range.
    pub fn amount(&self, row: usize, c: usize) -> i8 {
        if let Some(t) = self.tap_of(row) {
            return match self.col(c) {
                Col::Fixed(f) => self.taps.get(t, f).unwrap_or(0),
                Col::Reg(_) => 0,
            };
        }
        if row >= MAX_SOURCES {
            return 0;
        }
        match self.col(c) {
            Col::Fixed(f) => self.fixed[row][f.index()],
            Col::Reg(d) if d < self.num_dests => self.amounts[row][d],
            Col::Reg(_) => 0,
        }
    }

    /// Column `c`'s presence bits.
    fn present_bits(&self, c: usize) -> SourceBits {
        match self.col(c) {
            Col::Fixed(f) => self.fixed_present[f.index()],
            Col::Reg(d) if d < self.num_dests => self.present[d],
            Col::Reg(_) => 0,
        }
    }

    /// Whether `addr` is a mod destination, and its summed amount (−1..1).
    /// `None` = not primed; `Some(0.0)` = primed with no amounts set.
    /// A fixed column counts as primed once it has a route.
    pub fn mod_info_for(&self, addr: ParamAddr) -> Option<f32> {
        let c = self
            .col_of(addr)
            .filter(|&c| matches!(self.col(c), Col::Reg(_)) || self.present_bits(c) != 0)?;
        let total: i16 = (0..self.num_sources)
            .map(|si| self.amount(si, c) as i16)
            .sum();
        Some(clampf(total as f32 / 127.0, -1.0, 1.0))
    }

    /// Adjust the amount at the current cursor position. A no-op when
    /// `sel_col` is stale (e.g. left over from a Part with more
    /// destinations, not yet clamped by `clamp_cursor`) — otherwise this
    /// would write into a column with no destination, which a later prime
    /// landing on that same column would then inherit as a phantom amount
    /// (private issue #11).
    pub fn adjust_amount(&mut self, delta: i8) {
        if self.sel_col >= self.num_cols() {
            return;
        }
        let src = self.sel_source();
        let a = self.amount(src, self.sel_col);
        self.set(
            src,
            self.sel_col,
            (a as i16 + delta as i16).clamp(-127, 127) as i8,
        );
    }

    /// The grid column of destination `addr`, if the matrix has one: a
    /// fixed column always.
    pub fn col_of(&self, addr: ParamAddr) -> Option<usize> {
        match FixedCol::of(addr) {
            Some(f) => Some(f.index()),
            None => (0..self.num_dests)
                .find(|&d| self.dests[d].is_some_and(|x| x.addr == addr))
                .map(|d| FIXED_COLS + d),
        }
    }

    /// The amount of route `row → addr`; `None` when the route is absent.
    pub fn route(&self, row: usize, addr: ParamAddr) -> Option<i8> {
        self.col_of(addr)
            .filter(|&c| self.is_present(row, c))
            .map(|c| self.amount(row, c))
    }

    pub fn is_present(&self, row: usize, col: usize) -> bool {
        if let Some(t) = self.tap_of(row) {
            return matches!(self.col(col), Col::Fixed(f) if self.taps.get(t, f).is_some());
        }
        row < MAX_SOURCES && self.present_bits(col) & (1 << row) != 0
    }

    /// Set (and so create) cell (`row`, `col`); out of range, or an X
    /// cell, does nothing.
    pub fn set(&mut self, row: usize, col: usize, amount: i8) {
        if let Some(t) = self.tap_of(row) {
            if let Col::Fixed(f) = self.col(col) {
                self.taps.set(t, f, amount);
                self.bump();
            }
            return;
        }
        if row >= self.num_sources {
            return;
        }
        match self.col(col) {
            Col::Fixed(f) => {
                self.fixed[row][f.index()] = amount;
                self.fixed_present[f.index()] |= 1 << row;
            }
            Col::Reg(d) if d < self.num_dests => {
                self.amounts[row][d] = amount;
                self.present[d] |= 1 << row;
            }
            Col::Reg(_) => return,
        }
        self.bump();
    }

    /// MIX+MINUS: delete the route under the cursor.
    pub fn delete_selected(&mut self) {
        self.clear(self.sel_source(), self.sel_col);
    }

    /// Delete cell (`src`, `col`)'s route; out of range, or an X cell, does
    /// nothing.
    pub fn clear(&mut self, src: usize, col: usize) {
        if let Some(t) = self.tap_of(src) {
            if let Col::Fixed(f) = self.col(col) {
                self.taps.clear(t, f);
                self.bump();
            }
            return;
        }
        if src >= self.num_sources {
            return;
        }
        match self.col(col) {
            Col::Fixed(f) => {
                self.fixed[src][f.index()] = 0;
                self.fixed_present[f.index()] &= !(1 << src);
            }
            Col::Reg(d) if d < self.num_dests => {
                self.amounts[src][d] = 0;
                self.present[d] &= !(1 << src);
            }
            Col::Reg(_) => return,
        }
        self.bump();
    }

    /// Clamp the cursor and scroll position to the current source/
    /// destination counts, keeping the cursor inside the visible columns —
    /// the rule `move_col` uses. Call after `rebuild_sources`/
    /// `rebuild_dests_from_registry` (e.g. on a Part switch), whose new
    /// counts may be smaller than the cursor/scroll position left over from
    /// before (private issue #11).
    pub fn clamp_cursor(&mut self) {
        self.sel_row = self.sel_row.min(self.rows().saturating_sub(1));
        self.sel_col = self.sel_col.min(self.num_cols() - 1);
        self.scroll_x = self.scroll_x.min(self.max_scroll_x());
        self.follow_col();
    }

    /// Every source is on screen: rows never scroll.
    pub fn move_row(&mut self, delta: i8) {
        let new = self.sel_row as i32 + delta as i32;
        self.sel_row = new.clamp(0, self.rows().saturating_sub(1) as i32) as usize;
    }

    pub fn move_col(&mut self, delta: i8) {
        let new = self.sel_col as i32 + delta as i32;
        self.sel_col = new.clamp(0, self.num_cols() as i32 - 1) as usize;
        self.follow_col();
    }

    /// Scroll the columns; the cursor comes along when it would leave the
    /// screen, so the readout never names a hidden cell.
    pub fn scroll_h(&mut self, delta: i8) {
        let new = self.scroll_x as i32 + delta as i32;
        self.scroll_x = new.clamp(0, self.max_scroll_x() as i32) as usize;
        let last = (self.scroll_x + self.visible_cols()).min(self.num_cols()) - 1;
        self.sel_col = self.sel_col.clamp(self.scroll_x, last.max(self.scroll_x));
    }

    fn max_scroll_x(&self) -> usize {
        self.num_cols().saturating_sub(self.visible_cols())
    }

    /// Scroll just enough to show the cursor's column.
    fn follow_col(&mut self) {
        let vis = self.visible_cols();
        if self.sel_col < self.scroll_x {
            self.scroll_x = self.sel_col;
        } else if self.sel_col >= self.scroll_x + vis {
            self.scroll_x = self.sel_col + 1 - vis;
        }
    }

    pub fn visible_cols(&self) -> usize {
        VISIBLE_COLS
    }
}

impl Default for MatrixState {
    fn default() -> Self {
        Self::new()
    }
}

/// The cursor's gesture (ADR 0086): MIX + MINUS on a route deletes it;
/// on no route, where its columns come from, MIX + PLUS on a param.
pub const DELETE: Hint = &[Gesture("MIX + MINUS", "DELETES THE ROUTE")];
pub const PRIME: Hint = &[Gesture("MIX + PLUS", "ON A PARAM PRIMES IT")];
/// An X cell's: what a tap can reach (spec § 7). The spec's long form,
/// `OP5 · AUDIO RATE: …`, is 264 px, past the 216 a hint may take.
/// An X cell's readout: what its tap reaches, then why the cell takes no
/// amount.
pub const X_REACH: &str = "FREQ Q VCA FOLD";
pub const X_NOT: &str = "NOT A TAP DESTINATION";
pub const X_OP5: Hint = &[Gesture("OP5:", "FREQ Q VCA FOLD ONLY")];
pub const X_OP6: Hint = &[Gesture("OP6:", "FREQ Q VCA FOLD ONLY")];

impl MatrixState {
    /// `mods` routed as this matrix is (`ModState::sync_from_matrix`).
    pub fn sync_into(&self, mods: &mut ModState) {
        let columns = self.dests[..self.num_dests].iter().zip(0..).map(|(d, di)| {
            let amounts = core::array::from_fn(|si| self.amounts[si][di]);
            (d.map(|d| d.addr), amounts, self.present[di])
        });
        mods.sync_from_matrix(self.num_sources, (self.fixed, self.fixed_present), columns);
    }

    /// The hint under the cursor's route.
    pub fn hint(&self) -> Hint {
        if self.is_x(self.sel_row, self.sel_col) {
            return match self.row_source(self.sel_row) {
                RowSource::Tap(TapOp::Op6) => X_OP6,
                _ => X_OP5,
            };
        }
        if self.is_present(self.sel_source(), self.sel_col) {
            DELETE
        } else {
            PRIME
        }
    }
}
