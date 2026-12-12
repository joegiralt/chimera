// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::project::{
    self, Confirmed, Line, PartFrom, PartId, PartSource, ReplaceError, ReplaceGuard, SceneAsk,
    SlotKit,
};

use super::UiState;
use super::nav::{Browse, Location, PartChain, SettingsAt};
use super::settings::job::Job;
use super::settings::part::{Offer, PartCmd, slot_of};
use super::settings::prompt;
use super::settings::prompt::ReplaceTo;
use super::settings::replace::{Asked, Guarded, KitPending, LibraryAsk, PartAsk};
use super::settings::{Act, Ask, NamingFor};
use super::{browser, busy};

impl UiState {
    /// `src` through the guard, or its prompt.
    pub(super) fn guarded_part(&mut self, src: PartSource, to: ReplaceTo) {
        match ReplaceGuard::check(&self.project, self.template, src) {
            Ok(c) => self.replace(c),
            Err(n) => self.ask(Ask::ReplacePart(PartAsk::new(n), to)),
        }
    }

    /// A confirmed replace; on the Sound rung, then the Part's pages. A
    /// refused one says why and stays, and one that would lose a kit asks
    /// about it (ADR 0402).
    pub(super) fn replace(&mut self, c: Confirmed<PartSource>) {
        let (part, was) = (c.target().part, self.active_chain());
        let done = self.project.replace_part(c);
        self.replaced(part, was, done);
    }

    /// The kit's question answered REPLACE.
    pub(super) fn replace_kit(&mut self, load: Confirmed<SlotKit>) {
        let (part, was) = (load.target().source().part, self.active_chain());
        let done = self.project.replace_kit(load);
        self.replaced(part, was, done);
    }

    fn replaced(&mut self, part: PartId, was: PartChain, done: Result<(), ReplaceError>) {
        match done {
            Ok(()) => self.landed(part, was),
            Err(ReplaceError::Kit(asked)) => {
                let kit = KitPending::Slot(asked.into_pending());
                self.ask(Ask::LoadLibrary(LibraryAsk::kit(kit)));
            }
            Err(why) => self.error(Line::new(prompt::refused(&why))),
        }
    }

    /// SAVE PART FIRST's replace, then what the save left Stale: after the
    /// kit's question, if that opened.
    pub(super) fn replace_then(&mut self, c: Confirmed<PartSource>, stale: Option<Ask>) {
        self.replace(c);
        let waits = self.modal.is_some();
        self.stale_after(waits, stale);
    }

    /// After `part`'s Sound was replaced: from the Sound rung, its pages.
    pub(super) fn landed(&mut self, part: PartId, was: PartChain) {
        match self.loc.browse() {
            Some(_) => self.go(Location::part_home(
                part,
                self.project.part(part).sound.engine(),
            )),
            None => self.project_replaced(was),
        }
    }

    /// SAVE PART FIRST: the save `save` picks, then `then` with the
    /// replace it was asked for. With none, the prompt stays.
    pub(super) fn save_first<R: PartTarget, A: Guarded<Confirms = R>>(
        &mut self,
        ask: Asked<R, A>,
        save: fn(&Offer) -> Option<project::PartAction>,
        again: impl Fn(Asked<R, A>) -> Ask,
        then: fn(&mut UiState, Confirmed<R>, Option<Ask>),
    ) {
        let part = ask.source().part();
        let Some(a) = save(&Offer::of(&self.project, part)) else {
            self.error(prompt::pool_full(self.pool_full(part)));
            return self.ask(again(ask));
        };
        let stale = self.save_sound(a);
        match ask.save_then(&self.project, self.template) {
            Ok(c) => then(self, c, stale),
            Err(ask) => self.ask(again(ask)),
        }
    }

    /// A save of a Part, said; what it leaves Stale, to ask about.
    fn save_sound(&mut self, a: project::PartAction) -> Option<Ask> {
        let slot = slot_of(a.kind());
        let stale = match self.project.apply_part_action(a) {
            Ok(stale) => stale,
            Err(project::ActionRefused::Full(f)) => {
                self.refuse(Some(f));
                return None;
            }
            Err(project::ActionRefused::Gone) => return None,
        };
        self.toast.show(busy::Toast {
            text: prompt::saved_to(slot),
            ms: busy::Toast::SAVED_MS,
        });
        Ask::update_stale(stale, slot, &self.project)
    }

    /// The active Part's `c`, if `part_actions` offers it: SAVE TO PROJ's
    /// rows and RELOAD.
    pub(super) fn run_part_cmd(&mut self, c: PartCmd) {
        let Some(a) = Offer::of(&self.project, self.active_part).get(c) else {
            return;
        };
        match c {
            PartCmd::Reload => {
                let s = slot_of(a.kind());
                let src = PartSource {
                    part: self.active_part,
                    from: PartFrom::Slot(s),
                };
                match ReplaceGuard::check(&self.project, self.template, src) {
                    Ok(c) => self.replace(c),
                    Err(n) => self.ask(Ask::ReloadPart(Asked::new(n), s)),
                }
            }
            PartCmd::OverSlot | PartCmd::NewSlot => {
                if let Some(x) = self.save_sound(a) {
                    self.ask(x);
                }
            }
        }
    }

    /// MIX + EDIT on the Sound rung: Part `p`'s Sound over its slot, else
    /// to a new one, as SAVE TO PROJ's rows save it (ADR 0081).
    pub(super) fn save_part(&mut self, p: PartId) {
        match Offer::of(&self.project, p).first_save() {
            Some(a) => {
                if let Some(x) = self.save_sound(a) {
                    self.ask(x);
                }
            }
            None => self.refuse(self.pool_full(p)),
        }
    }

    /// Why `part`'s save isn't offered: what it needs against the gap;
    /// `None`, every slot taken.
    fn pool_full(&self, part: PartId) -> Option<project::PoolFull> {
        let needs = Offer::of(&self.project, part).save_needs();
        let free = self.project.pool().free();
        (needs > free).then_some(project::PoolFull { needs, free })
    }

    /// POOL FULL in the browser's band until the next input; elsewhere
    /// (SAVE TO PROJ), a toast.
    pub(super) fn refuse(&mut self, f: Option<project::PoolFull>) {
        if self.loc.browse().is_none() {
            return self.error(prompt::pool_full(f));
        }
        self.refusal = Some(f.map_or(Line::new(""), prompt::pool_needs));
        self.browser_dirty = true;
    }

    /// EDIT on an action row; `at` is its list.
    pub(super) fn run_act(&mut self, a: Act, at: Option<SettingsAt>) {
        if let Some(c) = a.part_cmd() {
            return self.run_part_cmd(c);
        }
        match a {
            Act::SaveProjectAs => self.queue(Job::Fresh(None)),
            Act::PartRename => {
                if let Some(at) = at.and_then(|s| s.list()) {
                    let p = self.active_part;
                    let n = self.project.part(p).sound.name;
                    self.name(at, NamingFor::RenamePart(p), n.as_str());
                }
            }
            Act::PartClear => self.clear_part(),
            Act::SaveToLibrary => self.name_for_library(self.active_part, None),
            // `part_cmd`'s.
            Act::PartReload => {}
            Act::SceneClear => self.ask_scene(false, |a| Ask::ClearScene(a, prompt::Choice::new())),
            Act::SceneReload => {
                self.ask_scene(true, |a| Ask::ReloadScene(a, prompt::Choice::new()))
            }
            Act::EnterDfu => self.ask(Ask::EnterDfu(prompt::Choice::new())),
            Act::PurgeUnusedSources => match self.project.unused_sources() {
                u if u.count == 0 => self.error(Line::new(prompt::NO_UNUSED)),
                u => self.ask(Ask::PurgeSources(u, prompt::Choice::new())),
            },
        }
    }

    /// SETTINGS › ORBIT's CLEAR or RELOAD, `open` on the playing scene:
    /// refused while a switch waits, as SCN's SAVE is. RELOAD (`dims`)
    /// with nothing to drop is dimmed, and inert before that: a dimmed row
    /// says nothing, whatever waits.
    fn ask_scene(&mut self, dims: bool, open: fn(SceneAsk) -> Ask) {
        let song = self.project.orbit();
        if dims && !song.edited() {
            return;
        }
        if song.queued().is_some() {
            return self.error(Line::new(prompt::SWITCH_PENDING));
        }
        self.ask(open(SceneAsk::of(song, song.current())));
    }

    /// CLEAR: the active Part to its engine's INIT, through the guard.
    fn clear_part(&mut self) {
        let src = PartSource {
            part: self.active_part,
            from: PartFrom::Init(self.active_engine()),
        };
        self.guarded_part(src, ReplaceTo::Init);
    }

    /// MIX+MINUS on the Sound rung: a filled slot no Part plays, asked.
    pub(super) fn ask_clear_slot(&mut self, b: Browse) {
        let Some(s) = browser::slot_at(b.cursor()) else {
            return;
        };
        if self.project.pool().get(s).is_none() {
            return;
        }
        match self.project.users(s) {
            u if u.is_empty() => self.ask(Ask::ClearSlot(s, prompt::Choice::new())),
            u => self.error(prompt::in_use(u)),
        }
    }

    /// What a change did, as a toast that isn't an error.
    pub(super) fn notice(&mut self, text: Line) {
        self.toast.show(busy::Toast {
            text,
            ms: busy::Toast::INFO_MS,
        });
    }

    pub(super) fn error(&mut self, text: Line) {
        self.toast.show(busy::Toast {
            text,
            ms: busy::Toast::ERROR_MS,
        });
    }
}

/// A replace aimed at one Part: SAVE PART FIRST saves that Part.
pub(super) trait PartTarget: project::Target {
    fn part(&self) -> PartId;
}

impl PartTarget for PartSource {
    fn part(&self) -> PartId {
        self.part
    }
}

impl PartTarget for project::LibraryPart {
    fn part(&self) -> PartId {
        self.part
    }
}
