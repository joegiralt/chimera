// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::addr::{BlockRead, BlockRef, ParamAddr};
use crate::project::{Line, PartFrom, PartId, PartSource};

use super::UiState;
use super::block_def::BlockDef;
use super::block_def::slot_addr;
use super::filter_panel::{JackSlot, RouteView};
use super::nav::{Browse, Location, PartChain};
use super::page::{PageKey, PageLayout};
use super::prime::prime_target;
use super::settings::prompt::ReplaceTo;
use super::view::{SlotCtx, View};
use super::{browser, part_page, renderer, view};

impl UiState {
    /// What the edited Part's page slots resolve against, on the ORBIT
    /// ring the location selects and under ORBIT's clock.
    #[inline(never)]
    pub(crate) fn ctx(&self) -> SlotCtx {
        let sound = &self.project.part(self.active_part).sound;
        let ctx = SlotCtx::read(&sound.params, self.sel_op)
            .on_clock(self.orbit.status.source)
            .on_rev(&self.project.perf().fx.reverb)
            .on_chorus(&self.project.perf().fx.chorus)
            .on_pages(self.theme.pages);
        let pad = self.project.selected_pad(self.active_part);
        let ctx = SlotCtx {
            delay: self.project.perf().fx.delay.kind(),
            delay_sync: self.project.perf().fx.delay.played_sync(),
            clash: self.clashes(),
            ..ctx
        }
        .on_kit(self.project.kit(self.active_part), pad);
        let base =
            view::SourceState::of(sound.params.tape(), sound.source_ref(), self.project.pool())
                .tape_routed(view::tape_routed(sound));
        let mut ctx = SlotCtx {
            heads: view::heads_hint(&self.project, self.active_part),
            ..ctx.on_source(self.src.state(self.active_part, base, &self.project))
        }
        .on_route(self.sel_route);
        ctx.prism = self.prism.view();
        let ctx = match PartChain::of(sound) {
            PartChain::Drum => ctx.on_drum(),
            PartChain::Algo
            | PartChain::AlgoFormant
            | PartChain::AlgoOps
            | PartChain::AlgoOpsFormant
            | PartChain::Modal
            | PartChain::Tape
            | PartChain::Va
            | PartChain::Prism => ctx,
        };
        match self.loc.orbit() {
            Some(o) => ctx.on_ring(o.ring()),
            None => ctx,
        }
    }

    /// Recompute the page identity and jump the display to its values.
    pub(super) fn enter_page(&mut self) {
        self.src.leave();
        self.page = PageKey::from_location(self.loc, self.page_def(), self.sel_op);
        // ALL's cells read what they moved on this page.
        self.prism.all = crate::ui::prism::all::AllShift::NEW;
        self.snap_display();
        self.renderer.orbit_cursor.snap(self.orbit.cursor as f32);
    }

    /// The six values the display animates toward: the page's slots, and on
    /// the mod matrix the selected route's amount in slot e.
    pub(super) fn display_values(&self) -> [f32; 6] {
        let def = self.page_def();
        let ctx = self.ctx();
        let mut values = page_values(self.page, def, &self.read(self.active_part), &ctx);
        let sound = &self.project.part(self.active_part).sound;
        for (i, value) in values.iter_mut().enumerate() {
            match view::view(def, i, &ctx) {
                View::Route { route, .. } => {
                    let (row, c) = route.cell(sound);
                    *value =
                        renderer::amount_value(self.matrix_state.amount(row.index(), c.index()));
                }
                // A jack shows what it acts as (a tap off ALGO: its default).
                View::Param { addr, .. } if addr.block == BlockRef::Filter => {
                    if let (Some(j), Some(spec)) = (JackSlot::of(addr.param), addr.spec()) {
                        let at = j.choices().iter().position(|&c| c == j.effective(sound));
                        *value = spec.normalize(at.unwrap_or(0) as f32);
                    }
                }
                _ => {}
            }
        }
        let song = self.project.orbit();
        for (i, value) in values.iter_mut().enumerate() {
            if let View::Orbit(c) = view::view(def, i, &ctx) {
                *value = c.value(song, &self.orbit, ctx.ring);
            }
        }
        if def.layout == PageLayout::Matrix {
            values[renderer::MATRIX_AMOUNT_SLOT] =
                renderer::amount_value(self.matrix_state.current_amount());
        }
        values
    }

    /// Show Part `part`'s routing in the matrix: source rows from its
    /// Sound's chain (ENV, LFO — even while the Mixer chain is on screen),
    /// destinations from its registry, amounts from its `ModState`. Call
    /// whenever the edited Part or its Sound changes.
    pub(super) fn load_matrix(&mut self, part: PartId) {
        self.matrix_state.load_sound(&self.project.part(part).sound);
        // The cursor may be left over from a Part with more destinations
        // than this one (private issue #11).
        self.matrix_state.clamp_cursor();
    }

    /// A route knob turned: set the cell it views to `f(amount)`, creating
    /// its route (a tap's cell on a jack holding one).
    pub(super) fn edit_route(&mut self, route: RouteView, f: impl FnOnce(i8) -> i8) {
        let (row, c) = route.cell(&self.project.part(self.active_part).sound);
        let a = self.matrix_state.amount(row.index(), c.index());
        self.matrix_state.set(row.index(), c.index(), f(a));
        self.sync_mod_state(self.active_part);
    }

    /// MIX + MINUS on a route knob: delete the route of the cell it views.
    pub(super) fn delete_route(&mut self, route: RouteView) {
        let (row, c) = route.cell(&self.project.part(self.active_part).sound);
        self.matrix_state.clear(row.index(), c.index());
        self.sync_mod_state(self.active_part);
    }

    /// Rebuild a part's audio-side `ModState` and taps from the matrix.
    pub(crate) fn sync_mod_state(&mut self, part: PartId) {
        let sound = self.project.edit_part(part).sound;
        self.matrix_state.sync_into(&mut sound.mod_state);
        if self.matrix_state.tap_rows {
            self.matrix_state.sync_taps(&mut sound.params.taps);
        }
    }

    /// The address the focused encoder edits, if its slot is bound. Leaf
    /// and DEMO slots are `Legacy`, so priming there does nothing; Mixer
    /// params are bound but not modulatable, so the registry refuses them.
    pub(super) fn current_param_addr(&self) -> Option<ParamAddr> {
        slot_addr(self.page_def(), self.focused_slot(), &self.ctx()).map(prime_target)
    }

    /// EDIT on the Sound rung: the entry under the cursor into `part`, then
    /// its pages.
    pub(super) fn load_sound(&mut self, part: PartId, b: Browse) {
        let cursor = b.cursor();
        // The init entries lead the pool slots; a coming-soon engine's
        // row only says so.
        let from = match browser::entry_at(cursor) {
            Some(browser::Entry::Slot(s)) => PartFrom::Slot(s),
            Some(browser::Entry::Init(e)) => PartFrom::Init(e),
            Some(browser::Entry::Soon(s)) => return self.notice(Line::new(s.toast())),
            None => return,
        };
        // An empty slot has nothing to ask about.
        if let PartFrom::Slot(s) = from
            && self.project.pool().get(s).is_none()
        {
            let engine = self.project.part(part).sound.engine();
            return self.go(Location::part_home(part, engine));
        }
        let to = match from {
            PartFrom::Slot(_) => ReplaceTo::Sound,
            PartFrom::Init(_) => ReplaceTo::Init,
        };
        self.guarded_part(PartSource { part, from }, to);
    }
}

/// Display values for `page`: Part pages through slot bindings, legacy pages
/// through `PageId`.
pub(super) fn page_values(
    page: PageKey,
    def: &BlockDef,
    params: &impl BlockRead,
    ctx: &SlotCtx,
) -> [f32; 6] {
    match page {
        PageKey::Part { .. } => part_page::values_under(def, params, ctx),
        PageKey::Legacy(p) => p.read_values(params),
    }
}
