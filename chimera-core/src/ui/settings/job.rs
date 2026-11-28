// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Card work the keys ask for: queued by `handle_input`, run by
//! `card_work` after it, under BUSY. A frame never touches the card.

use chimera_hal::store::{Store, StoreError};

use crate::name::{ProjectName, SoundName};
use crate::project::{
    self, CardOut, Confirmed, DeleteTarget, FreshFile, LibraryKit, Line, LoadLink, OverwriteTarget,
    PageAt, PartId, Pending, ProjectEntry, ProjectNote, ProjectSource, SaveTo, Swap,
};
use crate::storage::{Card, CardEvent, SystemSettings, SystemSync};
use crate::ui::UiState;
use crate::ui::busy::Toast;
use crate::ui::nav::{Column, ListAt, Location};

use super::listing::Validity;
use super::naming::proposed_name;
use super::prompt::Choice;
use super::replace::ProjectAsk;
use super::{Ask, NamingFor, SAVE_AS_AT, SaveAs, Screen, screen_path};

/// SETTINGS › PROJECT, the bar on SAVE PROJECT AS.
pub(crate) const SAVE_AS_LIST: ListAt = ListAt::at(&[SAVE_AS_AT.0], SAVE_AS_AT.1);

/// A load waiting on a save (SAVE THEN LOAD), and the name its prompt
/// showed, should it have to ask again.
#[derive(Debug)]
pub(crate) struct LoadAfter {
    pub pending: Pending<ProjectSource>,
    pub to: Option<ProjectName>,
    pub clear: ThenClear,
}

/// The load a save runs inside, if any.
pub(crate) type Then = Option<LoadAfter>;

/// CLEAR of the loaded project's own file: NEW saved over it once NEW
/// has loaded.
pub(crate) type ThenClear = Option<Confirmed<OverwriteTarget>>;

/// A confirmed load, and the clear it leads to.
pub(crate) fn load_job(go: Confirmed<ProjectSource>, clear: ThenClear) -> Job {
    match clear {
        Some(over) => Job::ClearOwn(go, over),
        None => Job::Load(go),
    }
}

/// One piece of card work.
#[derive(Debug)]
pub(crate) enum Job {
    /// Lists the card, then enters the Screen.
    List(Screen),
    /// SAVE over the project's own file.
    QuickSave(Then),
    /// SAVE PROJECT AS: the card listed, its next id, then NAMING.
    Fresh(Then),
    /// NAMING's answer: NAME EXISTS asks of the whole card, else it saves.
    Named(SaveAs),
    /// A save under the name given; the project takes it once saved.
    Save(SaveTo, ProjectName, Then),
    Load(Confirmed<ProjectSource>),
    /// CLEAR of the loaded project: NEW loads, then saves over its file.
    ClearOwn(Confirmed<ProjectSource>, Confirmed<OverwriteTarget>),
    Delete(Confirmed<DeleteTarget>),
    /// CLEAR of another project's file.
    Clear(Confirmed<OverwriteTarget>),
    /// The library's page at `PageAt`; on the browser, the cursor lands.
    LibraryList(PageAt),
    /// SAVE TO LIBRARY, named: the Part's Sound to a new library file.
    LibrarySave(PartId, SoundName),
    /// A confirmed library load: the file, then its source or `adopt`.
    LibraryLoad(Confirmed<LibraryKit>),
    /// The editor's (ADR 0289): the card listed again, nothing on screen
    /// moved; with a name, then a save under it into the next free id,
    /// never over another project (a listed name kept beside it, as KEEP
    /// BOTH does).
    Relist(Option<ProjectName>),
}

/// What card work borrows from the shell.
pub struct CardCx<'a, S: Store> {
    pub card: &'a mut Card,
    pub store: &'a mut S,
    pub sync: &'a mut SystemSync,
    pub settings: &'a mut SystemSettings,
}

impl UiState {
    /// Card work is queued: the shell shows BUSY before `card_work`.
    pub fn card_pending(&self) -> bool {
        self.job.is_some()
            || self.wants_list()
            || self.src.busy()
            || self.lib.busy()
            || self.wants_lib_list()
            || self.wants_lib_note()
    }

    /// LOAD or MANAGE on screen over a listing something moved.
    fn wants_list(&self) -> bool {
        self.listing.validity() == Validity::Stale
            && matches!(
                self.screen(),
                Some(Screen::LoadProject | Screen::ManageProjects)
            )
    }

    /// Once a frame, after `handle_input`: the queued job, then a re-list
    /// if LOAD or MANAGE shows a stale one. A load's swap goes to
    /// `publish` (settle, then publish), before any SYSTEM write.
    pub fn card_work<S: Store, R>(
        &mut self,
        _: &crate::errand::Errand,
        mut cx: CardCx<'_, S>,
        link: &LoadLink,
        publish: impl FnOnce(Swap, &UiState) -> R,
    ) -> Option<R> {
        self.src.recover(cx.card, cx.store, &mut self.project);
        // A Part's TUNING to its table (ADR 0240); closed, 12-TET.
        #[cfg(feature = "tuning")]
        {
            let (card, store) = (&mut *cx.card, &mut *cx.store);
            crate::bank2::ui_door(|d| d.tuning(self, card, store));
        }
        // At most one of the two streams: each refuses to start beside the other.
        if self.lib.busy() {
            self.lib_step(cx.card, cx.store);
        } else {
            self.src.work(cx.card, cx.store, &mut self.project);
        }
        let mut publish = Some(publish);
        let mut out = None;
        let mut next = self.job.take();
        while let Some(job) = next {
            next = self.run(job, &mut cx, link, &mut publish, &mut out);
        }
        if self.wants_list() {
            let _ = self.relist(cx.card, cx.store);
        }
        if self.wants_lib_list() {
            self.lib_list(cx.card, cx.store, PageAt::First);
        }
        if self.wants_lib_note() {
            self.lib_peek_note(cx.card, cx.store);
        }
        // The controller layers' reads and MIDI MAP's saves (ADR 0226).
        #[cfg(feature = "midi-map")]
        self.ctl_card(cx.card, cx.store);
        out
    }

    /// One job; what runs next in the same call.
    fn run<S: Store, R, F: FnOnce(Swap, &UiState) -> R>(
        &mut self,
        job: Job,
        cx: &mut CardCx<'_, S>,
        link: &LoadLink,
        publish: &mut Option<F>,
        out: &mut Option<R>,
    ) -> Option<Job> {
        // The library is outside the projects' listing.
        if !matches!(
            job,
            Job::List(_) | Job::LibraryList(_) | Job::LibrarySave(..) | Job::LibraryLoad(_)
        ) {
            self.listing.mark_stale();
        }
        match job {
            Job::List(s) => {
                let _ = self.relist(cx.card, cx.store);
                if s == Screen::ManageProjects && self.listing.is_empty() {
                    self.toast.show(Toast {
                        text: Line::new(self.listing.empty_reason()),
                        ms: Toast::ERROR_MS,
                    });
                } else {
                    self.go(Location::settings_at(screen_path(s), 0));
                }
                None
            }
            Job::QuickSave(then) => {
                let name = self.project.meta().name();
                match self.saved_to(cx, SaveTo::Own, name) {
                    ProjectNote::NoFile => {
                        if then.is_none() {
                            self.go(SAVE_AS_LIST.location());
                        }
                        Some(Job::Fresh(then))
                    }
                    n => self.after_save(n, then),
                }
            }
            Job::Fresh(then) => {
                match self.relist(cx.card, cx.store) {
                    Ok(fresh) => {
                        let at = self.loc.settings().and_then(|s| s.list());
                        let start = proposed_name(fresh.file().id());
                        let f = NamingFor::SaveAs(fresh, then);
                        self.name(at.unwrap_or(SAVE_AS_LIST), f, start.as_str());
                    }
                    Err(n) => self.show_note(n),
                }
                None
            }
            Job::Named(save) => self.check_name(cx, save),
            Job::Save(to, name, then) => {
                let n = self.saved_to(cx, to, name);
                self.after_save(n, then)
            }
            Job::Load(go) => {
                self.load_published(cx, go, link, publish, out);
                None
            }
            Job::ClearOwn(go, over) => {
                // A save over a file that moved would be refused only
                // after NEW had replaced RAM.
                let CardOut { out: ok, event } = project::still_over(cx.card, cx.store, &over);
                self.saw(event);
                if let Err(n) = ok {
                    self.show_note(n);
                    return None;
                }
                // Only NEW, loaded, saves over the file.
                self.load_published(cx, go, link, publish, out)?;
                let name = self.project.meta().name();
                Some(Job::Save(SaveTo::Over(over), name, None))
            }
            Job::Delete(c) => {
                let e = self.delete_project(cx.card, cx.store, cx.sync, cx.settings, c);
                self.saw(e);
                None
            }
            Job::Clear(c) => {
                let CardOut { out: r, event } =
                    project::clear_project(cx.card, cx.store, &self.project, c);
                self.saw(event);
                if let Err(n) = r {
                    self.show_note(n);
                }
                None
            }
            Job::LibraryList(at) => {
                self.lib_list(cx.card, cx.store, at);
                None
            }
            Job::LibrarySave(part, name) => self.lib_save(cx.card, cx.store, part, name),
            Job::LibraryLoad(go) => {
                self.lib_load(cx.card, cx.store, go);
                None
            }
            Job::Relist(name) => match (self.relist(cx.card, cx.store), name) {
                (Ok(fresh), Some(name)) => Some(Job::Save(SaveTo::Fresh(fresh), name, None)),
                (Err(n), Some(_)) => {
                    self.show_note(n);
                    None
                }
                (Ok(_) | Err(_), None) => None,
            },
        }
    }

    /// A load, published; `Some` when it replaced the project.
    fn load_published<S: Store, R, F: FnOnce(Swap, &UiState) -> R>(
        &mut self,
        cx: &mut CardCx<'_, S>,
        go: Confirmed<ProjectSource>,
        link: &LoadLink,
        publish: &mut Option<F>,
        out: &mut Option<R>,
    ) -> Option<()> {
        let f = publish.take()?;
        let (r, event) = self.load_with(cx, go, link, f);
        self.saw(event);
        let swapped = r.is_some().then_some(());
        *out = r.or(out.take());
        swapped
    }

    /// NAME EXISTS against the card in the slot: the listing, then any ids
    /// past it. There, the save takes the id free now; on another card it
    /// goes ahead, to be refused there.
    fn check_name<S: Store>(&mut self, cx: &mut CardCx<'_, S>, mut save: SaveAs) -> Option<Job> {
        // A card that can't be read drops the save, and any load it is in.
        let fresh = match self.relist(cx.card, cx.store) {
            Ok(f) => Some(f),
            Err(ProjectNote::NoIds) => None,
            Err(n) => {
                self.show_note(n);
                return None;
            }
        };
        let here = self.listing.vol() == Some(save.fresh.file().vol());
        if here && let Some(f) = fresh {
            save.fresh = f;
        }
        // A CLEAR inside this save saves NEW over its own file next: that
        // file is no name this save may take, or OVERWRITE THAT ONE would
        // void the clear (private #291).
        let own = save
            .then
            .as_ref()
            .and_then(|t| t.clear.as_ref())
            .map(|c| c.target().file());
        let not_own = |e: &ProjectEntry| Some(e.file()) != own;
        let mut taken = (0..self.listing.len())
            .filter_map(|i| self.listing.entry(i))
            .find(|e| e.is_named(&save.name) && not_own(e))
            .filter(|_| here);
        if here && taken.is_none() && self.listing.more() {
            let after = self
                .listing
                .entry(self.listing.len() - 1)
                .map_or(0, |e| e.id.get());
            let CardOut { out, event } = project::find_named(cx.card, cx.store, &save.name, after);
            self.saw(event);
            match out {
                Ok(e) => taken = e.filter(not_own),
                Err(n) => {
                    self.show_note(n);
                    return None;
                }
            }
        }
        match taken {
            Some(entry) => {
                self.ask(Ask::NameExists {
                    save,
                    entry,
                    choice: Choice::new(),
                });
                None
            }
            None => Some(Job::Save(SaveTo::Fresh(save.fresh), save.name, save.then)),
        }
    }

    /// A save's note, its event seen; a landed save becomes SYSTEM's last.
    fn saved_to<S: Store>(
        &mut self,
        cx: &mut CardCx<'_, S>,
        to: SaveTo,
        name: ProjectName,
    ) -> ProjectNote {
        let CardOut { out, event } = self.save(cx.card, cx.store, cx.sync, cx.settings, to, name);
        self.saw(event);
        out
    }

    /// After a save: the load it was inside runs only if it landed; another
    /// card in the slot offers SAVE AS there, the load still pending.
    fn after_save(&mut self, n: ProjectNote, then: Then) -> Option<Job> {
        match n {
            ProjectNote::Saved(_) => {
                self.show_note(n);
                let LoadAfter { pending, to, clear } = then?;
                match pending.save_then(&self.project, self.template) {
                    Ok(c) => Some(load_job(c, clear)),
                    Err(again) => {
                        let current = self.project.meta().name();
                        self.ask(Ask::LoadProject {
                            ask: ProjectAsk::new(again),
                            to,
                            current,
                            clear,
                        });
                        None
                    }
                }
            }
            ProjectNote::Card {
                err: StoreError::VolumeChanged(_),
                ..
            } => {
                self.ask(Ask::CardChanged(then, Choice::new()));
                None
            }
            n => {
                self.show_note(n);
                None
            }
        }
    }

    /// On MANAGE's commands, the entry they act on.
    fn manage_entry(&self) -> Option<ProjectEntry> {
        let s = self.loc.settings()?;
        match s.column()? {
            Column::Command(_) => self.listing.entry(s.row() as usize),
            Column::Projects => None,
        }
    }

    /// Another card in the slot: what was listed belongs to the old one.
    pub(crate) fn saw(&mut self, e: Option<CardEvent>) {
        if let Some(CardEvent::Swapped { .. }) = e {
            self.listing.swapped();
            self.lib.forget();
        }
    }

    /// Re-reads the card into the listing in one pass, keeps the bar on its
    /// rows, and gives the file a save as would take.
    fn relist<S: Store>(
        &mut self,
        card: &mut Card,
        store: &mut S,
    ) -> Result<FreshFile, ProjectNote> {
        let under_bar = self.manage_entry();
        let listing = &mut self.listing;
        let mut begun = false;
        let out = project::list_projects(card, store, &mut |e| {
            if !begun {
                listing.begin(e.vol);
                begun = true;
            }
            listing.push(e);
        });
        let vol = match *card {
            Card::Ready(v) => Some(v),
            Card::Failed { last, .. } => last,
            Card::Absent => None,
        };
        match (out.event, vol) {
            (Some(_), _) if begun => listing.ended(out.more),
            (Some(_), Some(v)) => {
                listing.begin(v);
                listing.ended(out.more);
            }
            _ => {
                let err = match out.note {
                    Some(ProjectNote::Card { err, .. }) => err,
                    _ => StoreError::Io,
                };
                listing.unreadable(err);
            }
        }
        // The rows just read are the new card's: its event is no news.
        if let (Some(_), Some(n)) = (out.event, out.note) {
            self.show_note(n);
        }
        if let Some(s) = self.loc.settings()
            && s.screen().is_some()
        {
            let rows = self.cx().dyn_rows;
            let mut to = self.loc.with_row_within(rows);
            if s.screen() == Some(Screen::ManageProjects) {
                // MANAGE always has a row; its commands are the listed
                // project's, so they close when it goes.
                if rows == 0 {
                    to = to.up().unwrap_or(to);
                } else if self.manage_entry().map(|e| e.file()) != under_bar.map(|e| e.file()) {
                    to = to.manage_list();
                }
            }
            self.go(to);
        }
        out.fresh.ok_or(out.note.unwrap_or(ProjectNote::NoIds))
    }
}
