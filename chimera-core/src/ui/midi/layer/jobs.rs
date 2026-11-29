// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt::Write;

use chimera_hal::store::{Store, StoreError};

use super::super::super::UiState;
use super::{Attach, CtlJob, Held, MapMark, MapPool, Read, SlotIx, W, word};
use crate::midi_map::MidiMap;
use crate::midi_map::ctl::{self};
use crate::name::SoundName;
use crate::project::{Line, PartId};
use crate::storage::{FileError, LoadError, Ready, SaveError};

impl UiState {
    /// Part `p` onto the map `want` names: its seats again if only the
    /// engine moved, a slot another Part shares, else a read into a free
    /// slot (with a card). A map gone from the card since it was found
    /// puts the Part on NONE (private #905).
    pub(super) fn ctl_attach(
        &mut self,
        p: PartId,
        want: Read,
        card: Option<(&mut dyn Store, &Ready)>,
    ) -> Attach {
        let i = p.index();
        let was = self.cc.ui().ctl.read[i];
        let same = was.is_some_and(|w| w.name == want.name && w.saves == want.saves);
        let pool = self.cc.split().1;
        let at = match want.name {
            None => None,
            Some(_) if same => pool.at[i],
            Some(n) => match (pool.holding(n, want.saves), card) {
                (Some(k), _) => {
                    // Held: found, as a read would have (private #905).
                    self.cc.ui().ctl.found |= 1 << i;
                    Some(k)
                }
                (None, None) => None,
                (None, Some((s, r))) => return self.ctl_read(p, n, want, was, s, r),
            },
        };
        self.cc.split().1.at[i] = at;
        self.cc.ui().ctl.read[i] = Some(want);
        self.reseat(p);
        Attach::NoRead
    }

    /// The editor's rename, asked of the map marked `was`, is still
    /// asked of the map the Part is on, `now`: the Part on another, or on
    /// none, it renames nothing and the box says MAP CHANGED.
    #[inline(never)]
    fn held(&mut self, now: Option<SoundName>, was: MapMark) -> bool {
        match now {
            Some(n) if MapMark::of(n) == was => true,
            Some(_) | None => {
                self.error(Line::new(word(W::Changed)));
                false
            }
        }
    }

    pub(super) fn ctl_job(&mut self, s: &mut dyn Store, r: &Ready, j: CtlJob) {
        let p = match j {
            CtlJob::Save(p, _)
            | CtlJob::Drop(p, _)
            | CtlJob::Rename(p, _)
            | CtlJob::RenameOf(p, ..)
            | CtlJob::Delete(p, _) => p,
        };
        let now = self.project.controller(p);
        if let CtlJob::RenameOf(_, _, of) = j
            && !self.held(now, of)
        {
            return;
        }
        let i = p.index();
        let saves = self.cc.ui().ctl.saves;
        let own = self.project.part(p).sound.map;
        let pool = self.cc.split().1;
        // The Parts a map moved under (a bit a Part), and what they move to.
        let got = match j {
            // Done at once by `ctl_ask_in`; never queued.
            CtlJob::Drop(..) => return,
            CtlJob::Delete(_, n) => job_delete(s, r, pool, n).map(|()| (Some(n), None)),
            CtlJob::Rename(_, n) | CtlJob::RenameOf(_, n, _) => match now {
                Some(was) if was != n => {
                    job_rename(s, r, pool, i, was, n).map(|()| (Some(was), Some(n)))
                }
                _ => return,
            },
            CtlJob::Save(_, n) => job_save(s, r, pool, p, saves, now, n, &own).map(|parts| {
                self.project.set_controller(p, Some(n));
                self.cc.ui().ctl.read[i] = Some(self.ctl_want(p, saves));
                if !own.is_empty() {
                    self.set_map(p, MidiMap::EMPTY);
                }
                self.reseat_all(parts | 1 << i);
                let mut l = Line::new(word(W::Saved));
                let _ = l.write_str(n.as_str());
                self.notice(l);
                (None, None)
            }),
        };
        match got {
            Ok((Some(from), to)) => {
                for q in PartId::ALL {
                    if self.project.controller(q) == Some(from) {
                        self.project.set_controller(q, to);
                        // Its slot follows: no read again.
                        self.cc.ui().ctl.read[q.index()] = Some(self.ctl_want(q, saves));
                    }
                }
                self.cc.ui().ctl.listed = false;
            }
            Ok((None, _)) => self.cc.ui().ctl.listed = false,
            Err(e) => {
                // A failed save may have read over the Part's slot: its map
                // is read again (the card's copy is whole).
                if let CtlJob::Save(..) = j {
                    self.cc.ui().ctl.read[i] = None;
                }
                match e {
                    JobErr::Busy => self.cc.ui().ctl.job = Some(j),
                    JobErr::Say(l) => self.error(l),
                }
            }
        }
    }

    /// MIDI MAP's job for the next card work: a save, a rename or the
    /// map's delete. One waits at a time: while another waits for the
    /// card, this one is refused on screen, never dropped unsaid. A row's
    /// drop is done here, in the map the Parts share. The door's
    /// `ctl_ask`.
    pub(in crate::ui) fn ctl_ask_in(&mut self, j: CtlJob) {
        if let CtlJob::Drop(p, b) = j {
            self.map_edit(p, |m| m.change(&b, None));
            return;
        }
        let c = &mut self.cc.ui().ctl;
        if c.job.is_some() {
            return self.error(Line::new(StoreError::Busy.message()));
        }
        c.job = Some(j);
    }

    /// Part `p`'s pick `d` steps along NONE and the listed maps.
    pub(crate) fn ctl_pick(&mut self, p: PartId, d: i8) {
        let Some(list) = self.cc.ui().ctl.listed() else {
            return;
        };
        let now = self.project.controller(p);
        let at = match now {
            None => 0,
            Some(n) => list.iter().position(|&x| x == Some(n)).map_or(0, |i| i + 1),
        };
        let to = (at as i32 + i32::from(d)).clamp(0, list.len() as i32) as usize;
        let next = to.checked_sub(1).and_then(|i| list[i]);
        // A name the card lacks sits at NONE's place: B down reaches NONE.
        if next != now {
            self.project.set_controller(p, next);
        }
    }
}

#[cfg(feature = "midi-map")]
fn load_words(e: LoadError) -> &'static str {
    match e {
        LoadError::Store(e) => e.message(),
        LoadError::File(e) => e.message(),
        LoadError::Missing | LoadError::Busy => StoreError::NotFound.message(),
    }
}

#[cfg(feature = "midi-map")]
pub(super) fn save_words(e: SaveError) -> &'static str {
    match e {
        // Another map holds the name's stem: it stays.
        SaveError::File(FileError::BadName) => word(W::Taken),
        SaveError::File(FileError::Bounds) => word(W::Full),
        SaveError::Store(e) => e.message(),
        SaveError::File(e) => e.message(),
        SaveError::Damaged => StoreError::Corrupt.message(),
    }
}

/// Why a map job stopped: the card busy (it runs again), or words to say.
#[cfg(feature = "midi-map")]
enum JobErr {
    Busy,
    Say(Line),
}

#[cfg(feature = "midi-map")]
fn load_err(e: LoadError) -> JobErr {
    match e {
        LoadError::Store(StoreError::Busy) => JobErr::Busy,
        e => JobErr::Say(Line::new(load_words(e))),
    }
}

#[cfg(feature = "midi-map")]
fn save_err(e: SaveError) -> JobErr {
    match e {
        SaveError::Store(StoreError::Busy) => JobErr::Busy,
        e => JobErr::Say(Line::new(save_words(e))),
    }
}

/// Map `n` deleted from the card; the slots holding it forgotten.
#[cfg(feature = "midi-map")]
fn job_delete(
    s: &mut dyn Store,
    r: &Ready,
    pool: &mut MapPool,
    n: SoundName,
) -> Result<(), JobErr> {
    ctl::delete(s, r, &n, &mut pool.buf).map_err(load_err)?;
    for (h, at) in pool.held.iter_mut().zip(0u8..) {
        if h.is_some_and(|h| h.name == n) {
            *h = None;
            for a in &mut pool.at {
                if *a == Some(SlotIx(at)) {
                    *a = None;
                }
            }
        }
    }
    Ok(())
}

/// Part `i`'s map `was` saved as `n`, then `was`'s pair deleted. A rename
/// never writes over a map of its new name.
#[cfg(feature = "midi-map")]
fn job_rename(
    s: &mut dyn Store,
    r: &Ready,
    pool: &mut MapPool,
    i: usize,
    was: SoundName,
    n: SoundName,
) -> Result<(), JobErr> {
    let Some(k) = pool.at[i] else {
        return Err(load_err(LoadError::Missing));
    };
    let MapPool {
        maps, held, buf, ..
    } = pool;
    if ctl::taken(s, r, &n, buf).map_err(load_err)? {
        return Err(JobErr::Say(Line::new(word(W::Taken))));
    }
    ctl::save(s, r, &n, buf, &maps[k.get()]).map_err(save_err)?;
    // The old name's pair goes once the new one is whole. Not retried: the
    // new file would read as taken; a failed delete leaves a copy.
    let _ = ctl::delete(s, r, &was, buf);
    let generation = ctl::generation(s, r, &n, buf).ok().flatten();
    if let Some(h) = &mut held[k.get()] {
        (h.name, h.dirty, h.generation) = (n, false, generation);
    }
    Ok(())
}

/// Part `p`'s own rows `own` saved into map `n`: `n` as a slot or the card
/// holds it, else, a save under a new name, the Part's map (`now`) copied.
/// The Parts on `n` after, a bit a Part.
#[cfg(feature = "midi-map")]
#[expect(
    clippy::too_many_arguments,
    reason = "its inputs belong to different owners: a struct would be built only to make this call"
)]
fn job_save(
    s: &mut dyn Store,
    r: &Ready,
    pool: &mut MapPool,
    p: PartId,
    saves: u8,
    now: Option<SoundName>,
    n: SoundName,
    own: &MidiMap,
) -> Result<u8, JobErr> {
    let i = p.index();
    let k = match pool.holding(n, saves) {
        Some(k) => k,
        None => {
            let k = pool.free_for(p);
            // The Part's map, copied before its slot may be read over.
            let from = pool.at[i]
                .filter(|_| now.is_some())
                .map(|f| pool.maps[f.get()]);
            // Read over from here: whatever the slot held is gone, so a
            // Part on it plays none until its map is read again.
            pool.held[k.get()] = None;
            let mine = pool.at[i] == Some(k);
            if mine {
                pool.at[i] = None;
            }
            let MapPool { maps, buf, .. } = &mut *pool;
            match ctl::load(s, r, &n, buf, &mut maps[k.get()]) {
                Ok(_) => {}
                Err(LoadError::Missing) => match from {
                    Some(f) => maps[k.get()] = f,
                    // SAFETY: the slot is a map's place.
                    None => unsafe { ctl::empty_at(&mut maps[k.get()]) },
                },
                Err(e) => return Err(load_err(e)),
            }
            k
        }
    };
    let mut next = pool.maps[k.get()];
    if next.absorb(own).is_err() {
        return Err(JobErr::Say(Line::new(word(W::Full))));
    }
    ctl::save(s, r, &n, &mut pool.buf, &next).map_err(save_err)?;
    pool.maps[k.get()] = next;
    let generation = ctl::generation(s, r, &n, &mut pool.buf).ok().flatten();
    pool.held[k.get()] = Some(Held {
        name: n,
        saves,
        dirty: false,
        generation,
    });
    pool.at[i] = Some(k);
    Ok(pool.on(k))
}
