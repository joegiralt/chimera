// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::addr::Op;
use crate::dsp::reverb::KnobMemory;
use crate::modulation::ModState;
use crate::params::ParamSnapshot;
use crate::project::{PartId, Project, ProjectStatus, TemplateCrc};

use super::block_def::BlockDef;
use super::blocks::UiRead;
use super::nav::{Browse, Location, NavCtx, NavKey, OrbitCx, PartChain, Step};
use super::page::PageKey;
use super::settings::Screen;
use super::settings::listing::{Listing, LoadRow};
use super::settings::part::SAVE_ROWS;
use super::theme_settings::{AlgoFirst, ThemeSettings};
use super::{NO_PAGE, UiState};
use super::{browser, busy, cell_text, learn, settings};
#[cfg(feature = "orbit")]
use crate::orbit::scene::SceneIdx;

impl UiState {
    /// The screensaver is up.
    pub fn asleep(&self) -> bool {
        self.idle.asleep()
    }

    /// `elapsed_ms` of wall time since the last call, for the screensaver:
    /// the shells' loops call it beside `step_toast`. `busy`: card work ran
    /// this frame, so `elapsed_ms` is its blocking time. A prompt, card work
    /// or that time is the user's attention, not idleness (and never wakes
    /// the screen).
    pub fn step_idle(&mut self, elapsed_ms: u32, busy: bool) {
        if busy || self.prompt_open() || self.card_pending() {
            self.idle.hold();
            return;
        }
        self.idle.tick(elapsed_ms, self.theme.saver.ms());
    }

    /// Once a frame: the toast, `elapsed_ms` after the last frame.
    pub fn step_toast(&mut self, elapsed_ms: u32) -> busy::ToastStep {
        self.toast.step(elapsed_ms)
    }

    /// Anywhere in SETTINGS: moving inside it is no exit. Leaving it is
    /// when SYSTEM syncs.
    pub fn in_settings(&self) -> bool {
        self.loc.settings().is_some()
    }

    pub(super) fn cx(&self) -> NavCtx {
        let mut cx = nav_cx(&self.project, self.algo_first);
        cx.dyn_rows = self.screen().map_or(0, |s| self.screen_rows(s)) as u8;
        cx.pages = self.theme.pages;
        cx
    }

    /// The Screen on show, if any.
    pub(super) fn screen(&self) -> Option<Screen> {
        self.loc.settings().and_then(|s| s.screen())
    }

    /// A Screen's rows, from the listing.
    fn screen_rows(&self, s: Screen) -> usize {
        match s {
            Screen::LoadProject => self.listing.load_rows(),
            Screen::ManageProjects => self.listing.len(),
            Screen::SaveToProj => SAVE_ROWS.len(),
            #[cfg(feature = "orbit")]
            Screen::SceneSaveTo => SceneIdx::ALL.len(),
            #[cfg(feature = "midi-map")]
            Screen::MidiMap => self.map_rows(),
        }
    }

    /// The card's projects as last listed.
    pub fn listing(&self) -> &Listing {
        &self.listing
    }

    /// LOAD PROJECT's row `i` as drawn.
    pub fn load_row(&self, i: usize) -> Option<LoadRow> {
        self.listing.load_row(i, self.project.meta().file())
    }

    /// What `cell_cx` borrows. Inlined into its one caller, `ed get` in
    /// bank 2: the box draws from `Frame`.
    #[inline(always)]
    pub(crate) fn cell_own(&self) -> cell_text::CellOwn {
        cell_text::CellOwn {
            ctx: self.ctx(),
            clock: self.clock,
            bank2: self.bank2,
            rev_clock: crate::meter::rev_clock(),
        }
    }

    /// What the edited Part's cells read for their text on `def`. A
    /// refused choice held on a cell is the box's, not the Sound's: none.
    #[inline(always)]
    pub(crate) fn cell_cx<'a>(
        &'a self,
        def: &'static BlockDef,
        own: &'a cell_text::CellOwn,
    ) -> cell_text::CellCx<'a> {
        cell_text::CellCx {
            def,
            ctx: &own.ctx,
            held: &None,
            part: self.project.part(self.active_part),
            // No cell has the focus here: SCALA's marquee (the one reader)
            // draws from its first letter.
            focus: usize::MAX,
            clock: &own.clock,
            bank2: &own.bank2,
            fx: &self.project.perf().fx,
            rev_clock: &own.rev_clock,
        }
    }

    /// The page shown: its def, `NO_PAGE` on lists, Screens and the Sound
    /// rung.
    pub fn page_def(&self) -> &'static BlockDef {
        page_def(self.loc, &self.cx())
    }

    /// Move to `to`: a Part's place selects that Part for editing (its
    /// matrix), and the page's values snap.
    pub(super) fn go(&mut self, to: Location) {
        let from = self.loc;
        // Pointing goes on through its Part's places (ADR 0288).
        #[cfg(feature = "midi-map")]
        if matches!(self.learn, learn::Learn::Pointing(_)) {
            self.point(learn::PointAct::Moved(to));
        } else {
            self.learn = learn::Learn::Off;
        }
        #[cfg(not(feature = "midi-map"))]
        {
            self.learn = learn::Learn::Off;
        }
        if from.browse().is_none() && to.browse().is_some() {
            self.lib.entered();
        }
        self.loc = to;
        if let Some(s) = to.settings() {
            let prev = match from.settings() {
                Some(f) if f.path() == s.path() => self.list_first as usize,
                _ => 0,
            };
            let len = match s.screen() {
                Some(sc) => self.screen_rows(sc),
                None => settings::rows(s.path()).len(),
            };
            let part = core::ptr::eq(settings::rows(s.path()), &settings::tree::PART[..]);
            #[cfg(feature = "midi-map")]
            let rows = match s.screen() {
                Some(Screen::MidiMap) => settings::view::MAP_ROWS,
                _ if part => settings::view::PART_ROWS,
                _ => settings::view::VISIBLE_ROWS,
            };
            #[cfg(not(feature = "midi-map"))]
            let rows = if part {
                settings::view::PART_ROWS
            } else {
                settings::view::VISIBLE_ROWS
            };
            let row = s.row() as usize;
            self.list_first = settings::view::first_visible_of(row, len, prev, rows) as u8;
        }
        if let Some(p) = to.part() {
            self.active_part = p;
            self.load_matrix(p);
        }
        self.browser_dirty = true;
        self.enter_page();
    }

    /// `ed part`: Part `p`'s key alone, in `input`'s order (a card or
    /// library load swallows it, it drops a prompt or a half-typed NAMING,
    /// waits for a job, then cancels learn), but on `p`'s own pages or
    /// mixer it stays put: there its key would flip between them. In ORBIT
    /// the keys are rings: nothing at all. A move retires what any press
    /// does (the toast, the prime and source notes) and wakes the screen.
    /// Inlined into `EdState::apply`, so it sits in bank 2 with it.
    #[inline(always)]
    pub(crate) fn follow_part(&mut self, p: PartId) {
        if self.loc.ladder_part() == Some(p)
            || self.loc.orbit().is_some()
            || self.src.loading()
            || self.lib.busy()
        {
            return;
        }
        if self.modal.take().is_some() {
            self.dropped();
        }
        if self.job.is_some() {
            return;
        }
        self.learn = learn::Learn::Off;
        let cx = self.cx();
        if let Step::Go(to) = self.loc.step(NavKey::Part(p), &cx, &mut self.recall) {
            self.idle.touch(false, true);
            self.prime_status = None;
            self.held = None;
            self.toast.dismiss();
            self.browser_dirty |= self.refusal.take().is_some();
            self.src.input();
            self.go(to)
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    /// Each reverb TYPE's knobs as last left.
    pub fn rev_knobs(&self) -> &KnobMemory {
        &self.rev_knobs
    }

    /// The knob memory, to fill before a load (tests only).
    #[cfg(any(test, feature = "test-support"))]
    pub fn rev_knobs_mut(&mut self) -> &mut KnobMemory {
        &mut self.rev_knobs
    }

    /// The cache is dropped first: a whole project assigned through this
    /// brings its own revision, which may be the one last hashed.
    pub fn project_mut(&mut self) -> &mut Project {
        self.status.invalidate();
        &mut self.project
    }

    /// NEW's CRC: a project whose `project_crc` equals it is `Pristine`.
    pub fn template(&self) -> TemplateCrc {
        self.template
    }

    /// The project's status now: hashes when the cache is behind (outside
    /// SETTINGS). Render reads the cache instead.
    pub fn project_status(&self) -> ProjectStatus {
        self.status.peek(&self.project, self.template)
    }

    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn status_hashes_for_test(&self) -> u32 {
        self.status.hashes_for_test()
    }

    /// The active Part's LEVEL LED reads `clip` with no time passed, as
    /// `update` does with the meter (the LED goldens).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn show_clip(&mut self, clip: f32) {
        self.clip[self.active_part.index()].step(clip, 0);
    }

    /// The status SETTINGS' footer draws; `None` outside SETTINGS.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn footer_status(&self) -> Option<ProjectStatus> {
        self.bands().map(|b| b.status)
    }

    /// Only SETTINGS draws the status, so only SETTINGS hashes, and only
    /// when the revision moved: `update` catches up on its first frame.
    pub(super) fn refresh_status(&mut self) {
        if self.in_settings() {
            self.status.get(&self.project, self.template);
        }
    }

    /// Part `part`'s blocks and SETTINGS › THEME, read only: reading leaves
    /// the project's revision alone.
    pub(super) fn read(&self, part: PartId) -> UiRead<'_> {
        UiRead {
            project: &self.project,
            part,
            theme: &self.theme,
            midi: &self.midi,
            random: &self.random,
        }
    }

    /// Returns a reference to the active part's params.
    pub fn params(&self) -> &ParamSnapshot {
        &self.project.part(self.active_part).sound.params
    }

    /// Returns a mutable reference to the active part's params.
    pub fn params_mut(&mut self) -> &mut ParamSnapshot {
        &mut self.project.edit_part(self.active_part).sound.params
    }

    /// Returns a reference to the active part's mod state.
    pub fn mod_state(&self) -> &ModState {
        &self.project.part(self.active_part).sound.mod_state
    }

    /// Returns a mutable reference to the active part's mod state.
    pub fn mod_state_mut(&mut self) -> &mut ModState {
        &mut self.project.edit_part(self.active_part).sound.mod_state
    }

    /// Current page identity.
    pub fn page(&self) -> PageKey {
        self.page
    }

    /// The slot the focus band shows on the current page: the last one
    /// turned there, slot a until then.
    pub fn focused_slot(&self) -> usize {
        self.focus.get(self.page_def().id)
    }

    /// The selected operator.
    pub fn selected_op(&self) -> Op {
        self.sel_op
    }
}

pub(super) fn nav_cx(project: &Project, first: AlgoFirst) -> NavCtx {
    let live = project.orbit().live();
    NavCtx {
        chains: PartId::ALL.map(|p| PartChain::of(&project.part(p).sound).ordered(first)),
        rev: project.perf().fx.reverb.kind,
        dyn_rows: 0,
        orbit: OrbitCx {
            targets: live.rings.map(|r| r.target.part()),
        },
        pages: ThemeSettings::DEFAULT.pages,
        opens: PartId::ALL.map(|p| {
            browser::entry_of(project.part(p).origin(), project.pool())
                .map_or_else(Browse::default, Browse::at)
        }),
    }
}

/// The page `at` shows; lists, Screens and the Sound rung show `NO_PAGE`.
pub(super) fn page_def(at: Location, cx: &NavCtx) -> &'static BlockDef {
    at.page(cx)
        .and_then(|(c, p)| c.def_at(p))
        .unwrap_or(&NO_PAGE)
}
