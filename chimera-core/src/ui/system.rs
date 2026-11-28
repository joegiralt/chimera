// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::storage::{BootNote, Card, Exit, LoadError, SystemSettings, SystemSync};
use chimera_hal::store::Store;

use crate::boot::RomDfu;
use crate::params::EngineType;
use crate::project::{self, Line, PartId, ProjectNote};

use super::midi_settings::MidiSettings;
use super::nav::{Location, PartChain};
use super::settings::prompt;
use super::settings::replace::said::Said;
use super::theme_settings::ThemeSettings;
use super::{PrimeStatus, SWEEP_STOPPED, UiState};
use super::{animation, busy};
#[cfg(feature = "bank2-gate")]
use crate::project::LoadLink;

impl UiState {
    /// Before a restart: SYSTEM synced to the card now, as leaving SETTINGS
    /// would. A restart never leaves SETTINGS, so a THEME change made in
    /// this visit would otherwise be lost. Writes the card.
    pub fn sync_system_now<S: Store>(
        &mut self,
        _: &crate::errand::Errand,
        sync: &mut SystemSync,
        card: &mut Card,
        store: &mut S,
        s: &mut SystemSettings,
    ) {
        s.theme = self.theme;
        // As if SETTINGS were left: `left_system` keeps the untouched mark.
        let _ = sync.left_system(false, s);
        let _ = sync.on_exit(card, store, s, self.project.meta().file());
        self.card = *card;
    }

    /// The DFU prompt's yes, once, after `sync_system_now`: the menu's
    /// path to DFU can't skip the card write.
    pub fn take_dfu_synced<S: Store>(
        &mut self,
        e: &crate::errand::Errand,
        sync: &mut SystemSync,
        card: &mut Card,
        store: &mut S,
        s: &mut SystemSettings,
    ) -> Option<Said<RomDfu>> {
        let yes = self.dfu.take()?;
        self.sync_system_now(e, sync, card, store, s);
        Some(yes)
    }

    /// The last MIX+PLUS outcome, shown in the focus band until the next
    /// encoder, button or page change (private issue #21).
    pub fn prime_status(&self) -> Option<PrimeStatus> {
        self.prime_status
    }

    /// The band's status, taken: the editor's route asks whether its pass
    /// set one. Always inlined, so bank 1 holds no copy (ADR 0198).
    #[inline(always)]
    pub(crate) fn take_prime_status(&mut self) -> Option<PrimeStatus> {
        self.prime_status.take()
    }

    /// The band's status, put back (`take_prime_status`).
    #[inline(always)]
    pub(crate) fn put_prime_status(&mut self, s: Option<PrimeStatus>) {
        self.prime_status = s;
    }

    /// The browser's refusal, the line under `POOL FULL`: `NEEDS 1.2K,
    /// 0.4K FREE`, or empty with every slot taken.
    pub fn refusal(&self) -> Option<&str> {
        self.refusal.as_ref().map(Line::as_str)
    }

    /// Where the UI is.
    pub fn location(&self) -> Location {
        self.loc
    }

    /// The UI's animation clock.
    pub fn clock(&self) -> animation::UiClock {
        self.clock
    }

    /// SETTINGS › THEME as last edited; the display shell applies it.
    pub fn theme(&self) -> ThemeSettings {
        self.theme
    }

    /// The theme SYSTEM held, set at boot before the first frame.
    pub fn set_theme(&mut self, t: ThemeSettings) {
        self.theme = t;
        self.order_pages();
    }

    /// Part `p`'s chain, as ALGO PAGES orders it.
    pub(super) fn chain_of(&self, p: PartId) -> PartChain {
        PartChain::of(&self.project.part(p).sound).ordered(self.algo_first)
    }

    /// ALGO PAGES' FIRST taken up (ADR 0300): the chains re-laid, a Part's
    /// page kept by its id. A turn of the cell, a card's SYSTEM or the
    /// editor may have changed it; each pass asks.
    pub(super) fn order_pages(&mut self) {
        let first = self.theme.algo_first;
        if first == self.algo_first {
            return;
        }
        let was = self.loc.part().map(|p| (p, self.chain_of(p)));
        self.algo_first = first;
        if let Some((p, was)) = was {
            let from = self.loc;
            self.loc = self.loc.rechained(p, was, &self.cx());
            if self.loc != from {
                self.enter_page();
            }
        }
    }

    /// Bank 2 as the boot judged it (ADR 0137), set before the first
    /// frame; a later change redraws in full.
    pub fn set_bank2(&mut self, s: crate::bank2::Bank2Status) {
        self.bank2 = Some(s);
    }

    pub fn bank2(&self) -> Option<crate::bank2::Bank2Status> {
        self.bank2
    }

    /// Lets go of everything that reads bank 2, before the door closes for
    /// a write: TAPE's voices fade off (`sound_off_tape`, CC 120's way: its
    /// DSP is about to go) and this waits, while `within`, for the audio to
    /// say none sounds. The UI never runs inside the audio interrupt, and
    /// the closed door cell stops every later door call; this only makes
    /// the cut a clean fade. The other engines play on. Timed out, the
    /// proxy is already silent: a few samples of fade, no fault. Only a
    /// gate build's `bank2 erase` closes a live door: an install writes
    /// only while it is closed.
    #[cfg(feature = "bank2-gate")]
    pub fn close_bank2(&mut self, link: &LoadLink, mut within: impl FnMut() -> bool) -> bool {
        link.shut_tape();
        while !link.tape_quiet() && within() {
            core::hint::spin_loop();
        }
        link.tape_quiet()
    }

    /// SETTINGS › MIDI CONFIG as last edited.
    pub fn midi(&self) -> MidiSettings {
        self.midi
    }

    /// The MIDI CONFIG SYSTEM held, set at boot before the first frame.
    pub fn set_midi(&mut self, m: MidiSettings) {
        self.midi = m;
    }

    /// Once a frame, after input: on leaving SETTINGS, syncs SYSTEM (one
    /// mount, which may load or save) and puts up what came of it. It draws
    /// nothing, so no BUSY covers a save too quick to read; a `Loaded`
    /// theme is applied here.
    pub fn sync_system<S: Store>(
        &mut self,
        _: &crate::errand::Errand,
        sync: &mut SystemSync,
        card: &mut Card,
        store: &mut S,
        s: &mut SystemSettings,
    ) {
        s.theme = self.theme;
        s.midi = self.midi;
        self.card = *card;
        if !sync.left_system(self.in_settings(), s) {
            return;
        }
        let r = sync.on_exit(card, store, s, self.project.meta().file());
        self.card = *card;
        if r == Ok(Exit::Loaded) {
            self.adopt_system(s);
        }
        if let Some(t) = busy::toast_for(&r) {
            self.toast.show(t);
        }
    }

    /// A start-up fault, or closed bank 2's `NEEDS UPDATE` for learn, as a
    /// toast held `Toast::BOOT_MS`.
    pub fn show_boot_fault(&mut self, text: &str) {
        self.toast.show(busy::Toast {
            text: Line::new(text),
            ms: busy::Toast::BOOT_MS,
        });
    }

    /// The boot's sweep, as a toast once it stopped for doubting boots in
    /// a row (ADR 0094): the card needs a computer's check, then `sweep`.
    pub fn note_sweep(&mut self, run: &chimera_hal::store::SweepRun) {
        if run.halted() {
            self.show_boot_fault(SWEEP_STOPPED);
        }
    }

    /// Bank 2 closed at boot, after the project's note: the reverb, TAPE
    /// and the rest of bank 2 play nothing, so the boot says so in
    /// ABOUT's words (`NEEDS UPDATE`, `SLOT IN USE`, private #544), unless a
    /// boot toast is up already (a load's error, SWEEP STOPPED): it keeps
    /// its place, and ABOUT still says it.
    pub fn note_bank2(&mut self) {
        if self.toast.text().is_some() {
            return;
        }
        if let Some(s) = self.bank2.filter(|s| !s.is_open()) {
            self.show_boot_fault(s.label());
        }
    }

    /// A project note as a toast: a save's time for SAVED, else an error's.
    pub fn show_note(&mut self, n: ProjectNote) {
        let ms = match n {
            ProjectNote::Saved(_) => busy::Toast::SAVED_MS,
            _ => busy::Toast::ERROR_MS,
        };
        self.toast.show(busy::Toast { text: n.line(), ms });
    }

    /// SYSTEM's boot note, after `boot_project`: a SYSTEM file this
    /// firmware can't read kept the defaults, so NEW's toast gives way to
    /// why (private #197). No card, no file or a card fault: the project's note,
    /// which mounted the card itself, stands.
    pub fn show_system_note(&mut self, note: Option<BootNote>) {
        match note {
            Some(BootNote::Error(LoadError::File(err))) => self.show_note(ProjectNote::File {
                err,
                subject: project::Subject::System,
            }),
            Some(
                BootNote::NoCard
                | BootNote::NoFile
                | BootNote::Error(LoadError::Store(_) | LoadError::Missing | LoadError::Busy),
            )
            | None => {}
        }
    }

    /// A load's note. A NEW that came up partial says so instead
    /// (`NEW: 2 SOUNDS SKIPPED`, as info) unless the note is an error,
    /// which wins: one toast at a time.
    pub(super) fn show_note_or_skipped(&mut self, note: Option<ProjectNote>) {
        let skipped = self.project.take_new_skipped();
        match (note, skipped) {
            (None | Some(ProjectNote::NewProject), Some(k)) => self.notice(prompt::new_skipped(k)),
            (Some(n), _) => self.show_note(n),
            (None, None) => {}
        }
    }

    /// The active Part's engine, before a replace.
    pub(super) fn active_engine(&self) -> EngineType {
        self.project.part(self.active_part).sound.engine()
    }

    /// The active Part's chain, before a replace (`project_replaced`).
    pub(super) fn active_chain(&self) -> PartChain {
        self.chain_of(self.active_part)
    }
}
