// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::Controls;
use chimera_hal::store::StoreError;

use crate::name::ProjectName;
use crate::project::{self, Confirmed, LibNote, Line, PartId, ProjectSource, ReplaceGuard, SaveTo};

use super::UiState;
use super::nav::{Column, Location, SettingsAt};
#[cfg(any(test, feature = "test-support"))]
use super::settings;
use super::settings::job::{Job, LoadAfter, ThenClear, load_job};
use super::settings::listing::{Pick, refusal};
use super::settings::manage::{Command, Run, Whose};
use super::settings::part::{Offer, PartCmd};
use super::settings::prompt;
use super::settings::replace::{ProjectAsk, Reply, said};
#[cfg(feature = "midi-map")]
use super::settings::screen_path;
use super::settings::{Answered, Ask, Done, Modal, ModalStep, NamingFor, SaveAs, Screen};
use super::{busy, hold};

impl UiState {
    /// A frame for the prompt or NAMING.
    pub(super) fn modal_input(&mut self, m: Modal, c: &impl Controls, p: &hold::Presses) {
        // Only the Sound rung's browser redraws for a prompt's change.
        let sound = self.loc.browse().is_some();
        let key = |m: &Modal| match m {
            Modal::Prompt(a) if sound => Some(a.key()),
            _ => None,
        };
        let was = key(&m);
        match m.input(c, p, &self.project) {
            ModalStep::Open(m) => {
                self.browser_dirty |= key(&m) != was;
                self.modal = Some(m);
            }
            ModalStep::Refused(f, n) => {
                self.modal = Some(Modal::Naming(f, n));
                self.toast.show(busy::Toast {
                    text: Line::new("NAME IS EMPTY"),
                    ms: busy::Toast::ERROR_MS,
                });
            }
            ModalStep::Done(d) => {
                self.closed();
                self.done(d);
            }
        }
    }

    /// A cancel drops what the prompt held.
    fn done(&mut self, d: Done) {
        use project::{DeleteTarget, OverwriteTarget};
        use prompt::{
            AlsoUsesAnswer as U, CardChangedAnswer as CC, ClearAnswer as C, NameExistsAnswer as N,
        };
        let Done::Answered(a) = d else {
            return self.named(d);
        };
        match a {
            Answered::ReplacePart(r, to) => match r {
                Reply::Confirmed(c) => self.replace(c),
                Reply::SaveFirst(ask) => self.save_first(
                    ask,
                    Offer::first_save,
                    |x| Ask::ReplacePart(x, to),
                    UiState::replace_then,
                ),
                Reply::Cancel => {}
            },
            Answered::ReloadPart(r, s) => match r {
                Reply::Confirmed(c) => self.replace(c),
                Reply::SaveFirst(ask) => {
                    // Over its own slot, the reload would undo nothing and
                    // leave the slot's other Parts Stale.
                    let new_slot = |o: &Offer| o.get(PartCmd::NewSlot);
                    let again = |x| Ask::ReloadPart(x, s);
                    self.save_first(ask, new_slot, again, UiState::replace_then)
                }
                Reply::Cancel => {}
            },
            Answered::LoadLibrary(r) => self.library_answered(r),
            Answered::UpdateStale(reverts, a) => {
                if a.picked() == Some(U::Update) {
                    // Each as offered: a Part edited since refuses its own.
                    for r in reverts.into_iter().flatten() {
                        let _ = self.project.apply_part_action(r);
                    }
                }
            }
            Answered::ClearSlot(s, a) => {
                if a.picked() != Some(C::Clear) {
                    return;
                }
                let orphan = self
                    .project
                    .orphaned_by_clear(s)
                    .zip(self.project.pool().get(s));
                let orphan = orphan.map(|(c, e)| prompt::unused_after_clear(e.name(), c));
                match self.project.pool_clear(s) {
                    Err(project::InUse(u)) => self.error(prompt::in_use(u)),
                    Ok(()) => {
                        if let Some(l) = orphan {
                            self.notice(l);
                        }
                    }
                }
            }
            #[cfg(feature = "midi-map")]
            Answered::MapDelete(d, a) => {
                if a.picked() == Some(prompt::DeleteAnswer::Delete) {
                    self.map_deleted(d);
                }
            }
            Answered::LoadProject { reply, to, clear } => match reply {
                Reply::Confirmed(c) => self.queue(load_job(c, clear)),
                Reply::SaveFirst(ask) => {
                    // Clearing its own file: the edits go to a new one,
                    // so the file the clear confirmed is untouched.
                    let own = self.project.meta().file().is_some() && clear.is_none();
                    let then = Some(LoadAfter {
                        pending: ask.into_pending(),
                        to,
                        clear,
                    });
                    self.queue(if own {
                        Job::QuickSave(then)
                    } else {
                        Job::Fresh(then)
                    })
                }
                Reply::Cancel => {}
            },
            Answered::NameExists(save, entry, a) => {
                let to = match (said(a), a.picked()) {
                    (Some(yes), _) => {
                        SaveTo::Over(Confirmed::<OverwriteTarget>::answered(&entry, yes))
                    }
                    (None, Some(N::KeepBoth)) => SaveTo::Fresh(save.fresh),
                    (None, _) => return,
                };
                self.queue(Job::Save(to, save.name, save.then));
            }
            Answered::CardChanged(then, a) => {
                if a.picked() == Some(CC::SaveAs) {
                    self.queue(Job::Fresh(then));
                }
            }
            Answered::Delete(c, a) => {
                if let Some(yes) = said(a) {
                    self.queue(Job::Delete(Confirmed::<DeleteTarget>::answered(
                        c.entry(),
                        yes,
                    )))
                }
            }
            Answered::SaveOver(c, a) => {
                if let Some(yes) = said(a) {
                    let over = Confirmed::<OverwriteTarget>::answered(c.entry(), yes);
                    let name = self.project.meta().name();
                    self.queue(Job::Save(SaveTo::Over(over), name, None))
                }
            }
            Answered::SaveSceneOver(ask, a) => {
                if let Some(yes) = said(a) {
                    let n = ask.slot().index();
                    self.scene_answered(Confirmed::said(ask, yes), |ui, yes| {
                        ui.project.orbit_mut().overwrite_scene(yes)?;
                        ui.scene_saved(n);
                        Ok(())
                    });
                }
            }
            Answered::ClearScene(ask, a) => {
                if let Some(yes) = said(a) {
                    self.scene_answered(Confirmed::said(ask, yes), |ui, yes| {
                        ui.relanding(|s| s.clear_scene(yes))
                    });
                }
            }
            Answered::ReloadScene(ask, a) => {
                if let Some(yes) = said(a) {
                    self.scene_answered(Confirmed::said(ask, yes), |ui, yes| {
                        ui.relanding(|s| s.reload_scene(yes))
                    });
                }
            }
            Answered::Clear(c, a) => {
                if let Some(yes) = said(a) {
                    let over = Confirmed::<OverwriteTarget>::answered(c.entry(), yes);
                    match Whose::of(c.entry(), self.project.meta().file()) {
                        Whose::Other => self.queue(Job::Clear(over)),
                        Whose::Loaded => self.guarded_load(ProjectSource::New, None, Some(over)),
                    }
                }
            }
            Answered::EnterDfu(a) => self.dfu = said(a),
            Answered::PurgeSources(a) => {
                if a.picked() == Some(prompt::PurgeAnswer::Purge) {
                    let sounding = self.project.pool().table().sounding();
                    self.project.purge_unused_sources(sounding);
                }
            }
        }
    }

    /// NAMING's answer.
    fn named(&mut self, d: Done) {
        match d {
            Done::Named(NamingFor::RenameLoaded, name) => self.project.set_name(name),
            Done::Named(NamingFor::RenamePart(part), name) => {
                self.project.edit_part(part).sound.name = name
            }
            Done::Named(NamingFor::SaveAs(fresh, then), name) => {
                self.queue(Job::Named(SaveAs { fresh, name, then }))
            }
            Done::Named(NamingFor::SaveToLibrary(part, back), name) => {
                if let Some(b) = back {
                    self.go(Location::sound_at(part, b));
                }
                self.queue(Job::LibrarySave(part, name))
            }
            Done::Cancelled(NamingFor::SaveToLibrary(part, Some(b))) => {
                self.go(Location::sound_at(part, b))
            }
            #[cfg(feature = "midi-map")]
            Done::Named(NamingFor::Controller(part, rename), name) => {
                use crate::ui::midi::layer::CtlJob;
                self.go(Location::settings_at(screen_path(Screen::MidiMap), 0));
                self.ctl_ask(match rename {
                    true => CtlJob::Rename(part, name),
                    false => CtlJob::Save(part, name),
                })
            }
            #[cfg(feature = "midi-map")]
            Done::Cancelled(NamingFor::Controller(..)) => {
                self.go(Location::settings_at(screen_path(Screen::MidiMap), 0))
            }
            Done::Cancelled(_) | Done::Answered(_) => {}
        }
    }

    /// Card work for `card_work`: one a frame, the first asked; none
    /// beside a library load or a SOURCE card job, and it says so.
    pub(super) fn queue(&mut self, j: Job) {
        if self.job.is_none() && !self.lib.busy() && !self.src.busy() {
            self.job = Some(j);
        } else {
            self.card_busy();
        }
    }

    /// A refused card job's toast.
    #[inline(always)]
    pub(super) fn card_busy(&mut self) {
        self.lib_note(LibNote::Store(StoreError::Busy));
    }

    /// SOURCE turned on `part`: none while a library load is pending.
    pub(super) fn turn_source(&mut self, part: PartId, delta: i8) {
        if !self.lib.busy() {
            self.src.turn(&mut self.project, part, delta);
        }
    }

    /// MIX + PLUS on SOURCE's card row: none beside a SOURCE card job, one
    /// passing over files among them, and it says so. (A library load takes
    /// the key before it.)
    pub(super) fn load_source(&mut self, part: PartId) {
        if self.src.busy() {
            self.card_busy();
        } else {
            self.src.load(&mut self.project, part);
        }
    }

    /// MENU hold: SAVE over the project's own file; NEW goes to SAVE AS.
    pub(super) fn quick_save(&mut self) {
        self.queue(Job::QuickSave(None));
    }

    /// EDIT on LOAD PROJECT's row `row`.
    pub(super) fn run_load(&mut self, row: u8) {
        match self.listing.load_pick(row as usize) {
            Some(Pick::Entry(e)) => self.load_entry(&e),
            Some(Pick::CreateNew) => self.guarded_load(ProjectSource::New, None, None),
            Some(Pick::Retry) => self.queue(Job::List(Screen::LoadProject)),
            Some(Pick::Inert) | None => {}
        }
    }

    /// A listed file's load; an errored one says why.
    fn load_entry(&mut self, e: &project::ProjectEntry) {
        if let Some(n) = refusal(e) {
            return self.show_note(n);
        }
        let src = ProjectSource::File {
            id: e.id,
            vol: e.vol,
        };
        self.guarded_load(src, e.name, None)
    }

    /// `src` through the guard, or its prompt; `clear` follows the load.
    fn guarded_load(&mut self, src: ProjectSource, to: Option<ProjectName>, clear: ThenClear) {
        match ReplaceGuard::check(&self.project, self.template, src) {
            Ok(c) => self.queue(load_job(c, clear)),
            Err(n) => {
                let current = self.project.meta().name();
                self.ask(Ask::LoadProject {
                    ask: ProjectAsk::new(n),
                    to,
                    current,
                    clear,
                })
            }
        }
    }

    /// EDIT on MANAGE's command column: the command the table lets run on
    /// the listed project under the bar.
    pub(super) fn run_manage(&mut self, s: SettingsAt) {
        let Some(Column::Command(i)) = s.column() else {
            return;
        };
        let (Some(cmd), Some(c)) = (Command::at(i), self.listing.chosen(s.row() as usize)) else {
            return;
        };
        let w = Whose::of(c.entry(), self.project.meta().file());
        match cmd.on(w) {
            Ok(Run::Load) => self.load_entry(c.entry()),
            Ok(Run::SaveOver) => self.ask(Ask::SaveOver(c, prompt::Choice::new())),
            Ok(Run::RenameLoaded) => {
                if let Some(at) = s.list() {
                    let n = self.project.meta().name();
                    self.name(at, NamingFor::RenameLoaded, n.as_str());
                }
            }
            Ok(Run::Clear) => self.ask(Ask::Clear(c, prompt::Choice::new())),
            Ok(Run::Delete) => self.ask(Ask::Delete(c, prompt::Choice::new())),
            Err(_) => {}
        }
    }

    /// MANAGE's command `c` as drawn for the project under the bar.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn manage_command_row(&self, c: Command) -> Option<settings::view::ListRow<'static>> {
        let s = self.loc.settings()?;
        s.column()?;
        let e = self.listing.entry(s.row() as usize);
        Some(c.row(e.map(|e| Whose::of(&e, self.project.meta().file()))))
    }
}
