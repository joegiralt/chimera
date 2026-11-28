// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::UiState;
#[cfg(any(test, feature = "test-support"))]
use super::nav::PartChain;
use super::nav::{ListAt, SettingsAt};
use super::settings;
#[cfg(any(feature = "midi-map", test, feature = "test-support"))]
use super::settings::Screen;
#[cfg(any(test, feature = "test-support"))]
use super::settings::job::Job;
use super::settings::naming::Naming;
#[cfg(any(test, feature = "test-support"))]
use super::settings::prompt::ReplaceTo;
#[cfg(any(test, feature = "test-support"))]
use super::settings::replace::PartAsk;
use super::settings::view::PartBand;
use super::settings::{Ask, Modal, NamingFor, PART_ROW};
#[cfg(any(test, feature = "test-support"))]
use crate::project::Line;
#[cfg(any(test, feature = "test-support"))]
use crate::project::PartId;
#[cfg(any(test, feature = "test-support"))]
use crate::project::PartSource;
#[cfg(any(test, feature = "test-support"))]
use crate::project::ReplaceGuard;

impl UiState {
    /// Whether a prompt is open.
    pub fn prompt_open(&self) -> bool {
        self.prompt().is_some()
    }

    /// The highlighted pill of an open prompt.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn prompt_pick(&self) -> Option<usize> {
        self.prompt().map(|a| a.with_view(|v| v.picked()))
    }

    pub(super) fn prompt(&self) -> Option<&Ask> {
        match &self.modal {
            Some(Modal::Prompt(a)) => Some(a),
            _ => None,
        }
    }

    /// SETTINGS' breadcrumb as drawn.
    pub fn crumbs(&self) -> Option<settings::view::Crumbs> {
        self.bands().map(|b| b.crumbs())
    }

    pub(super) fn bands(&self) -> Option<settings::view::Bands<'_>> {
        self.loc.settings().map(|at| self.bands_at(at))
    }

    /// SETTINGS' breadcrumb at `at`, as drawn there: an open NAMING's
    /// crumb ends it.
    pub fn crumbs_at(&self, at: SettingsAt) -> settings::view::Crumbs {
        self.bands_at(at).crumbs()
    }

    fn bands_at(&self, at: SettingsAt) -> settings::view::Bands<'_> {
        use settings::view::BandsModal;
        settings::view::Bands {
            at,
            active: self.active_part,
            first: self.list_first as usize,
            name: self.project.meta().name(),
            status: self.status.cached(),
            modal: self.modal.as_ref().map(|m| match m {
                Modal::Prompt(_) => BandsModal::Prompt,
                Modal::Naming(f, n) => BandsModal::Naming { naming: n, of: f },
            }),
            listing: &self.listing,
            loaded: self.project.meta().file(),
            part: (at.path().first() == Some(&PART_ROW))
                .then(|| PartBand::of(&self.project, self.active_part)),
            #[cfg(feature = "midi-map")]
            map: (at.screen() == Some(Screen::MidiMap)).then(|| self.map_band()),
            scene: self.project.orbit().current(),
            orbit: self.orbit_band(at),
            text: self.theme.text,
        }
    }

    /// In the ORBIT branch, the playing scene's band.
    #[cfg(feature = "orbit")]
    fn orbit_band(&self, at: SettingsAt) -> Option<settings::view::OrbitBand> {
        (at.path().first() == Some(&settings::ORBIT_ROW))
            .then(|| settings::view::OrbitBand::of(self.project.orbit()))
    }

    #[cfg(not(feature = "orbit"))]
    fn orbit_band(&self, _: SettingsAt) -> Option<settings::view::OrbitBand> {
        None
    }

    /// NAMING, if it is open.
    pub fn naming(&self) -> Option<&Naming> {
        match &self.modal {
            Some(Modal::Naming(_, n)) => Some(n),
            _ => None,
        }
    }

    pub(super) fn ask(&mut self, a: Ask) {
        self.open(Modal::Prompt(a));
    }

    /// NAMING over PART's list, its bar on MIDI MAP, starting from the
    /// Part's controller map's name (ADR 0226); `rename`: MIX+EDIT's, the
    /// map renamed, if the Part has one (ADR 0255).
    #[cfg(feature = "midi-map")]
    pub(super) fn name_controller(&mut self, rename: bool) {
        let p = self.active_part;
        let at = ListAt::at(&[PART_ROW], settings::tree::MIDI_MAP_ROW);
        let n = self.project.controller(p);
        let start = n.as_ref().map_or("CONTROLLER", |n| n.as_str());
        self.name(at, NamingFor::Controller(p, rename && n.is_some()), start);
    }

    /// NAMING takes a list's band, so it opens on one: `at`.
    pub(super) fn name(&mut self, at: ListAt, f: NamingFor, start: &str) {
        self.go(at.location());
        self.open(Modal::Naming(f, Naming::new(start)));
    }

    fn open(&mut self, m: Modal) {
        self.modal = Some(m);
        self.browser_dirty |= self.loc.browse().is_some();
    }

    /// The screen beneath redraws whole once a modal closes.
    pub(super) fn closed(&mut self) {
        self.region_set.prev_screen = None;
        self.browser_dirty |= self.loc.browse().is_some();
    }

    /// The prompt dropped unanswered: what SAVE PART FIRST left Stale,
    /// waiting on the kit's question, goes with it (private #1060). Inlined: a
    /// store beside each drop's `closed`, not a call of its own.
    #[inline(always)]
    pub(crate) fn dropped(&mut self) {
        self.lib.drop_after();
        self.closed();
    }

    /// The open prompt's question and reason.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn prompt_words_for_test(&self) -> Option<(Line, Line)> {
        self.prompt()
            .map(|a| a.with_view(|v| (Line::new(v.question), Line::new(v.reason))))
    }

    /// Which prompt is open.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn prompt_kind_for_test(&self) -> Option<settings::AskKind> {
        self.prompt().map(Ask::kind)
    }

    /// SETTINGS' footer legend as drawn.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn legend_for_test(&self) -> Option<&'static str> {
        self.bands().map(|b| b.legend())
    }

    /// EDIT's load of `src` from the Sound rung, guard and all: how tests
    /// reach an engine the browser no longer lists (TAPE, ADR 0132).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn load_for_test(&mut self, src: PartSource) {
        self.guarded_part(src, ReplaceTo::Init)
    }

    /// The active Part's Sound was replaced under `was`'s chain: what a
    /// load does after it (`project_replaced`).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn replaced_for_test(&mut self, was: PartChain) {
        self.project_replaced(was)
    }

    /// A replace from `src` that asks opens its prompt; whether it did.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn ask_replace_for_test(&mut self, src: PartSource) -> bool {
        match ReplaceGuard::check(&self.project, self.template, src) {
            Ok(_) => false,
            Err(n) => {
                self.ask(Ask::ReplacePart(PartAsk::new(n), ReplaceTo::Sound));
                true
            }
        }
    }

    /// NAMING's title, if open.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn naming_title_for_test(&self) -> Option<&'static str> {
        match &self.modal {
            Some(Modal::Naming(f, _)) => Some(f.title()),
            _ => None,
        }
    }

    /// LOAD PROJECT's listing asked for, as its row asks.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn queue_load_list_for_test(&mut self) {
        self.queue(Job::List(Screen::LoadProject));
    }

    /// Card work is queued for `card_work`.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn job_queued_for_test(&self) -> bool {
        self.job.is_some()
    }

    /// SOURCE has card work queued.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn src_busy_for_test(&self) -> bool {
        self.src.busy()
    }

    /// SOURCE turned on `part` with no card listed: its listing asked for.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn start_source_list_for_test(&mut self, part: PartId) {
        self.turn_source(part, 1);
    }

    /// NAMING on `at` for the loaded project (`None`) or Part `part`'s Sound.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn rename_for_test(&mut self, at: ListAt, part: Option<PartId>, start: &str) {
        let f = part.map_or(NamingFor::RenameLoaded, NamingFor::RenamePart);
        self.name(at, f, start);
    }
}
