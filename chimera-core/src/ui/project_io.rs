// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::storage::{Card, CardEvent, Exit, SystemSettings, SystemSync};
use chimera_hal::store::Store;

use crate::name::ProjectName;
use crate::project::{
    self, CardOut, Confirmed, DeleteTarget, LoadLink, ProjectFile, ProjectNote, ProjectSource,
    SaveTo, Swap,
};
use crate::storage::ProjectId;

use super::UiState;
use super::nav::PartChain;
use super::settings::job::CardCx;

impl UiState {
    /// After a load or a boot replaced the project: the active Part's
    /// engine and matrix, the page, and its values snapped, not lerped
    /// (projects spec § Loading while playing: the voice fade covers it).
    /// Its pages go home when its engine is no longer `was`'s (ADR 0066),
    /// else keep the page by id.
    pub(super) fn project_replaced(&mut self, was: PartChain) {
        self.src.forget();
        self.held = None;
        let part = self.active_part;
        let cx = self.cx();
        if let (Some(_), Some(p)) = (self.loc.page(&cx), self.loc.part())
            && self.loc.settings().is_none()
            && !self.loc.on_mixer()
            && self.loc.browse().is_none()
        {
            self.loc = self.loc.rechained(p, was, &cx);
        }
        self.load_matrix(part);
        self.enter_page();
        self.browser_dirty = true;
    }

    /// Boot step 2, after SYSTEM: SYSTEM's last project, or NEW and why.
    pub fn boot_project<S: Store>(
        &mut self,
        card: &mut Card,
        store: &mut S,
        last: Option<ProjectId>,
    ) {
        let was = self.active_chain();
        let note = project::boot_project(card, store, last, &mut self.project);
        self.show_note_or_skipped(note);
        self.orbit.booted(self.project.orbit_mut());
        self.rev_knobs.clear();
        self.cc.clear();
        self.project_replaced(was);
    }

    /// SAVE, a first save / SAVE AS or SAVE OVER (`SaveTo`). A save that
    /// lands becomes SYSTEM's last project. A bare file isn't a place to
    /// save:
    ///
    /// ```compile_fail,E0308
    /// # use chimera_core::storage::{Card, SystemSync};
    /// # let mut s = chimera_hal::testkit::MemStore::new(1);
    /// # let mut card = Card::new();
    /// # let (mut sync, mut set, _) = SystemSync::boot(&mut card, &mut s);
    /// let mut ui = chimera_core::ui::UiState::new();
    /// let to = chimera_core::project::new_project_id(&mut card, &mut s).out.unwrap().file();
    /// ui.save_project(&mut card, &mut s, &mut sync, &mut set, to);
    /// ```
    pub fn save_project<S: Store>(
        &mut self,
        card: &mut Card,
        store: &mut S,
        sync: &mut SystemSync,
        settings: &mut SystemSettings,
        to: SaveTo,
    ) -> Option<CardEvent> {
        let name = self.project.meta().name();
        let CardOut { out, event } = self.save(card, store, sync, settings, to, name);
        self.show_note(out);
        event
    }

    /// `save_project` under `name`, without the toast.
    pub(super) fn save<S: Store>(
        &mut self,
        card: &mut Card,
        store: &mut S,
        sync: &mut SystemSync,
        settings: &mut SystemSettings,
        to: SaveTo,
        name: ProjectName,
    ) -> CardOut<ProjectNote> {
        let n = project::save_project_as(card, store, &mut self.project, to, name);
        if let (ProjectNote::Saved(_), Some(f)) = (n.out, self.project.meta().file()) {
            self.remember(card, store, sync, settings, f);
        }
        n
    }

    /// Replaces the project as `go` confirmed. A file that loads becomes
    /// SYSTEM's last project; `+ NEW` and a fallback to NEW leave it.
    ///
    /// On a swap, `publish` settles the `Swap` (`LOAD_ACK_TIMEOUT_MS`) and
    /// publishes the project, and its result comes back. It runs before the
    /// SYSTEM write: from the bump to the publish the audio holds the note
    /// queues, so no card write may sit in that gap (ADR 0046).
    // The card, SYSTEM and the audio each take their own: no struct
    // groups them.
    #[expect(
        clippy::too_many_arguments,
        reason = "its inputs belong to different owners: a struct would be built only to make this call"
    )]
    pub fn load_project<S: Store, R>(
        &mut self,
        card: &mut Card,
        store: &mut S,
        sync: &mut SystemSync,
        settings: &mut SystemSettings,
        go: Confirmed<ProjectSource>,
        link: &LoadLink,
        publish: impl FnOnce(Swap, &UiState) -> R,
    ) -> Option<R> {
        let mut cx = CardCx {
            card,
            store,
            sync,
            settings,
        };
        self.load_with(&mut cx, go, link, publish).0
    }

    /// `load_project`, and what its mount found.
    pub(super) fn load_with<S: Store, R>(
        &mut self,
        cx: &mut CardCx<'_, S>,
        go: Confirmed<ProjectSource>,
        link: &LoadLink,
        publish: impl FnOnce(Swap, &UiState) -> R,
    ) -> (Option<R>, Option<CardEvent>) {
        let was = self.active_chain();
        let out = project::load_project(cx.card, cx.store, &mut self.project, go, link);
        // Refused after the bump (ADR 0099): the project is as it was, so
        // nothing past the publish runs.
        let busy = matches!(out.note, Some(ProjectNote::Busy(_)));
        self.show_note_or_skipped(out.note);
        let Some(swap) = out.swap else {
            return (None, out.event);
        };
        // Before the publish: it carries the load to the runner.
        self.orbit.loaded(link.epoch(), self.project.orbit_mut());
        let published = publish(swap, self);
        if busy {
            return (Some(published), out.event);
        }
        // A project stores only its TYPE's knobs (reverb TYPEs spec § A
        // TYPE change loads that TYPE's knobs).
        self.rev_knobs.clear();
        // Every Part's Sound is new, its `Loads` unmoved: no ramp survives.
        self.cc.clear();
        self.project_replaced(was);
        // Only a file load sets it: NEW, loaded or fallen back to, has none.
        if let Some(f) = self.project.meta().file() {
            self.remember(cx.card, cx.store, cx.sync, cx.settings, f);
        }
        (Some(published), out.event)
    }

    /// Deletes the confirmed file (`project::delete_project`); a refusal or a card
    /// error shows its note. If SYSTEM names it as its card's last project
    /// (possible after `+ NEW`), it names none, so the next boot is NEW,
    /// not PROJECT NOT FOUND.
    pub fn delete_project<S: Store>(
        &mut self,
        card: &mut Card,
        store: &mut S,
        sync: &mut SystemSync,
        settings: &mut SystemSettings,
        c: Confirmed<DeleteTarget>,
    ) -> Option<CardEvent> {
        let file = c.target().file();
        let CardOut { out, event } = project::delete_project(card, store, &self.project, c);
        match out {
            // A failed write: the next save, load or SETTINGS exit retries
            // SYSTEM; until then a boot falls back to NEW and says why.
            Ok(()) => {
                if sync.forget(card, store, settings, file) == Ok(Exit::Loaded) {
                    self.adopt_system(settings);
                }
            }
            Err(n) => self.show_note(n),
        }
        event
    }

    /// `f` becomes its card's last project in SYSTEM; a card SYSTEM was
    /// taken from brings its theme. A failed write leaves the toast to the
    /// project's note: the next save, load or SETTINGS exit retries it.
    fn remember<S: Store>(
        &mut self,
        card: &mut Card,
        store: &mut S,
        sync: &mut SystemSync,
        settings: &mut SystemSettings,
        f: ProjectFile,
    ) {
        if sync.write(card, store, settings, f) == Ok(Exit::Loaded) {
            self.adopt_system(settings);
        }
    }

    /// A card's SYSTEM, taken: its theme and MIDI CONFIG.
    pub(super) fn adopt_system(&mut self, s: &SystemSettings) {
        self.theme = s.theme;
        self.midi = s.midi;
    }
}
