// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Each Part's controller map (ADR 0226, 0323): one flat list of up to 90
//! rows, held in a pool of shared slots in AXI (`MapPool`), read from the
//! card when a Part picks it, written back when edited, the card's maps
//! listed for MIDI MAP's pick, and the save, rename and delete run as card
//! work. A Part plays its map through 16 seats (`Layers::layers`), the
//! binding slots after its Sound's own: a map change seats its ECHO rows
//! first, then rows in order; a row heard unseated takes the resting seat
//! heard least recently (`UiState::seat_where`). Bank 2's, as `ui::midi`
//! is.

// Without `midi-map` the door never reads a map: none of this runs.
#![cfg_attr(
    not(feature = "midi-map"),
    allow(
        dead_code,
        unused_imports,
        reason = "the MIDI MAP page builds only with midi-map"
    )
)]

use chimera_hal::store::{Store, StoreError, VolumeId};

use super::super::UiState;
use crate::hw::MAX_PARTS;
use crate::midi_map::ctl::{self, ControllerMap, FileBuf, MAX_MAPS};
use crate::midi_map::{Binding, MAP_LEN, MapFull, MidiMap};
use crate::name::SoundName;
use crate::params::EngineType;
use crate::project::{Line, PartId};
use crate::storage::{Generation, LoadError, Ready, SaveError};

#[cfg(feature = "midi-map")]
mod jobs;
mod layers;
mod pool;

#[cfg(feature = "midi-map")]
use jobs::save_words;
use layers::seats_of;

/// Each Part's seats; none without `midi-map` (the bench builds, deaf).
const LAYERS: usize = if cfg!(feature = "midi-map") {
    MAX_PARTS
} else {
    0
};

/// A Part's seats: the binding slots after its Sound's 16.
pub const SEATS: usize = MAP_LEN;
const _: () = assert!(SEATS <= 16, "`Layers::seat`'s resting set is a `u16`");

/// No seats: a named static, so its image is bank 2's.
static NO_LAYER: MidiMap = MidiMap::EMPTY;

/// What a Part's map was read for: the map, the engine (its seats), and
/// the read count then.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Read {
    name: Option<SoundName>,
    engine: EngineType,
    saves: u8,
}

/// A map's name as a queued rename carries it: FNV-1a 32 of its padded
/// bytes, not the name, so the job and the editor's act are no wider than
/// the widest they were (the act queue is ITCM's). Bytes, to align as a
/// name does. Two names of one mark: the rename takes the other map only
/// if the Part also moved to it while the job waited.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct MapMark([u8; 4]);

impl MapMark {
    /// `n`'s mark. Inlined: the editor's check takes it in its own slot.
    #[inline(always)]
    pub(crate) fn of(n: SoundName) -> MapMark {
        // A counted loop: an array's iterator is an instance bank 1 holds.
        let (bytes, mut h, mut i) = (n.padded(), 0x811C_9DC5u32, 0);
        while i < bytes.len() {
            h = (h ^ u32::from(bytes[i])).wrapping_mul(0x0100_0193);
            i += 1;
        }
        MapMark(h.to_le_bytes())
    }
}

/// Card work MIDI MAP asked for.
#[derive(Clone, Copy)]
pub enum CtlJob {
    /// The Part's rows saved into map `name`, which the Part then picks.
    Save(PartId, SoundName),
    /// Row `b` dropped from the Part's map: done at once in the map the
    /// Parts share (`ctl_ask_in`), the card's copy written by card work.
    Drop(PartId, Binding),
    /// The Part's map renamed: every Part on it follows.
    Rename(PartId, SoundName),
    /// Map `.1`, the one DELETE named, deleted from the card: every Part on
    /// it plays NONE.
    Delete(PartId, SoundName),
    /// The browser editor's rename (ADR 0289), asked of the map marked
    /// `.2`: the Part on another by the card work, nothing is renamed.
    RenameOf(PartId, SoundName, MapMark),
}

/// A pool slot's index, below `MAX_PARTS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SlotIx(u8);

impl SlotIx {
    const fn get(self) -> usize {
        self.0 as usize
    }
}

/// What a pool slot holds: its map's name, the read count it was read at,
/// the card's generation it matches, and whether the card's copy is behind
/// it. Always written whole by `pool_at` (`None`) or a read: never read
/// from the zeroed static, where a niche in `Option<Held>` could make all
/// zero a `Some`.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Held {
    name: SoundName,
    saves: u8,
    dirty: bool,
    generation: Option<Generation>,
}

/// The maps the Parts play (ADR 0323): one slot a Part at most, so a pick
/// never runs out; Parts on one map share its slot. And the file buffer
/// every card read and write of a map goes through. A fixed static in AXI
/// (`MidiSlot::take`), about 6 KB.
pub struct MapPool {
    maps: [ControllerMap; MAX_PARTS],
    held: [Option<Held>; MAX_PARTS],
    /// Each Part's slot; `None`, no map.
    at: [Option<SlotIx>; MAX_PARTS],
    buf: FileBuf,
    /// The map a Part on none plays: empty, never written. Here, not a
    /// static, so a read of it names no bank-2 symbol the outliner can
    /// share into bank 1 (ADR 0175).
    none: ControllerMap,
}

/// The pool empty, built at `p`.
///
/// # Safety
/// `p` is valid for a write of `MapPool`.
#[inline(never)]
pub(super) unsafe fn pool_at(p: *mut MapPool) {
    use core::ptr::addr_of_mut;
    // SAFETY: each field of the caller's `*p`, written whole; the maps and
    // the buffer are plain bytes, all zero empty.
    unsafe {
        core::ptr::write_bytes(addr_of_mut!((*p).maps), 0, 1);
        core::ptr::write_bytes(addr_of_mut!((*p).buf), 0, 1);
        core::ptr::write_bytes(addr_of_mut!((*p).none), 0, 1);
        super::fill(
            addr_of_mut!((*p).held).cast::<Option<Held>>(),
            MAX_PARTS,
            None,
        );
        super::fill(
            addr_of_mut!((*p).at).cast::<Option<SlotIx>>(),
            MAX_PARTS,
            None,
        );
    }
}

/// Each Part's seats and what its map was read for, the card's maps as
/// last listed, and the job waiting.
#[derive(Clone, Copy)]
pub struct Layers {
    /// Each Part's seated map rows.
    layers: [MidiMap; LAYERS],
    /// When each seat was last taken or heard, by `tick`.
    stamp: [[u16; SEATS]; LAYERS],
    tick: u16,
    read: [Option<Read>; MAX_PARTS],
    /// A bit a Part whose last read found its map: only such a map gone
    /// since was removed (private #905); a name the card never held stays.
    found: u8,
    /// Moves when every map should be read again: another card, a `put`.
    saves: u8,
    /// `maps_put` when last seen: a console `put` or `rm` since reads every
    /// map again.
    puts: u8,
    pub(in crate::ui) list: [Option<SoundName>; MAX_MAPS],
    pub(in crate::ui) listed: bool,
    /// The card holds more maps than `list`.
    pub(in crate::ui) more: bool,
    pub(in crate::ui) job: Option<CtlJob>,
    /// The card last worked on: another reads every map again.
    vol: Option<VolumeId>,
    /// The last card work found no card: an edited map waits for the next
    /// card work another need runs, so no pass mounts for it alone.
    no_card: bool,
}

/// Nothing read, built at `p`: a few stores, not a static's image (ADR
/// 0251).
///
/// # Safety
/// `p` is valid for a write of `Layers`.
#[inline(never)]
pub(super) unsafe fn rest_at(p: *mut Layers) {
    use core::ptr::addr_of_mut;
    // SAFETY: each field of the caller's `*p`, written whole.
    unsafe {
        let maps = addr_of_mut!((*p).layers).cast::<MidiMap>();
        for i in 0..size_of::<[MidiMap; LAYERS]>() / size_of::<MidiMap>() {
            MidiMap::empty_at(maps.add(i));
        }
        core::ptr::write_bytes(addr_of_mut!((*p).stamp), 0, 1);
        addr_of_mut!((*p).tick).write(0);
        super::fill(
            addr_of_mut!((*p).read).cast::<Option<Read>>(),
            MAX_PARTS,
            None,
        );
        addr_of_mut!((*p).found).write(0);
        addr_of_mut!((*p).saves).write(0);
        addr_of_mut!((*p).puts).write(crate::midi_map::maps_put());
        super::fill(
            addr_of_mut!((*p).list).cast::<Option<SoundName>>(),
            MAX_MAPS,
            None,
        );
        addr_of_mut!((*p).listed).write(false);
        addr_of_mut!((*p).more).write(false);
        addr_of_mut!((*p).job).write(None);
        addr_of_mut!((*p).vol).write(None);
        addr_of_mut!((*p).no_card).write(false);
    }
}

/// The words a save or a delete says, `|` between: a named static, so its
/// bytes are bank 2's.
static WORDS: [u8; 118] =
    *b"SAVED |MAP FULL|CONTROLLER|NONE|IN |NO CONTROLLER MAP|NAME TAKEN|CARD HOLDS MORE: 16 SHOWN|\
MIX+EDIT RENAME|MAP CHANGED";

#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum W {
    Saved,
    Full,
    Controller,
    None,
    In,
    NoMap,
    Taken,
    More,
    Whole,
    Changed,
}

#[inline(never)]
pub(super) fn word(w: W) -> &'static str {
    super::pick(&WORDS, w as u8)
}

/// What a Part's map read did with the card.
enum Attach {
    /// Shared or emptied: no card read.
    NoRead,
    /// One card read this pass.
    Read,
    /// The card was busy: nothing changed.
    Busy,
}

#[cfg(feature = "midi-map")]
impl UiState {
    /// What Part `p`'s map should be read for now.
    fn ctl_want(&self, p: PartId, saves: u8) -> Read {
        Read {
            name: self.project.controller(p),
            engine: self.project.part(p).sound.params.engine(),
            saves,
        }
    }

    /// Part `p`'s map as it plays: an empty one before the door ran.
    /// Inlined: a shared call into bank 2 is what the outliner moves into
    /// bank 1 (ADR 0175).
    #[inline(always)]
    pub(in crate::ui) fn part_map(&self, p: PartId) -> &ControllerMap {
        match self.cc.pool() {
            Some(pool) => pool.map(p),
            // SAFETY: `take` points `maps` at the slot's pool, zeroed at
            // boot; its `none` is plain bytes, all zero an empty map, and
            // never written. Only that field is read before a build.
            None => unsafe { &*core::ptr::addr_of!((*self.cc.maps).none) },
        }
    }

    /// Part `p`'s seats filled again from its map: ECHO rows first, then
    /// rows in order (`seats_of`); its slots at rest if they changed.
    pub(in crate::ui) fn reseat(&mut self, p: PartId) {
        let s = &self.project.part(p).sound;
        let (own, engine) = (s.map, s.params.engine());
        let (ui, pool) = self.cc.split();
        let l = seats_of(pool.map(p), &own, engine);
        // Seats as they were: nothing moving is stopped.
        match ui.ctl.layers.get_mut(p.index()) {
            Some(x) if !same_rows(x, &l) => *x = l,
            Some(_) | None => return,
        }
        self.cc.reset_part(p);
    }

    /// The Parts in `parts` (a bit a Part) reseated: their map changed.
    pub(in crate::ui) fn reseat_all(&mut self, parts: u8) {
        for p in PartId::ALL {
            if parts >> p.index() & 1 != 0 {
                self.reseat(p);
            }
        }
    }

    /// Part `p`'s map `f`-edited in place (`true`: changed): the card's
    /// copy written by the next card work, every Part on it reseated.
    /// `MAP FULL` said. Whether it changed.
    pub(in crate::ui) fn map_edit(
        &mut self,
        p: PartId,
        f: impl FnOnce(&mut ControllerMap) -> Result<bool, MapFull>,
    ) -> bool {
        let (_, pool) = self.cc.split();
        match pool.edit(p, f) {
            Ok(parts) => {
                self.reseat_all(parts);
                parts != 0
            }
            Err(MapFull) => {
                self.error(Line::new(word(W::Full)));
                false
            }
        }
    }

    /// Row `k` of Part `p`'s map made `b` (`map_edit`). The one call of
    /// `ControllerMap::set` for a row edit: three callers sharing its call
    /// set-up are what the outliner moves into bank 1 (ADR 0175).
    #[inline(never)]
    pub(in crate::ui) fn map_row_set(&mut self, p: PartId, k: usize, b: Binding) -> bool {
        self.map_edit(p, |m| m.set(k, b).map(|()| true))
    }

    /// Card work waits: a job, a map to read or write, or MIDI MAP open
    /// unlisted. The door's `ctl_due`.
    // Out of line: the editor's wrappers (`ed_cue::ctl_due`, `ctl_work`)
    // call it, and it stays in the MIDI UI's group.
    #[inline(never)]
    pub(in crate::ui) fn ctl_due_in(&self) -> bool {
        let mapping = self.screen() == Some(super::super::settings::Screen::MidiMap);
        let Some(m) = self.cc.built() else {
            return mapping
                || PartId::ALL
                    .iter()
                    .any(|&p| self.project.controller(p).is_some());
        };
        let c = &m.ctl;
        c.job.is_some()
            || (!c.no_card && self.cc.pool().is_some_and(|p| p.dirty().is_some()))
            || c.puts != crate::midi_map::maps_put()
            || (!c.listed && mapping)
            || PartId::ALL
                .iter()
                .any(|&p| c.read[p.index()] != Some(self.ctl_want(p, c.saves)))
    }

    /// Part `p`'s map `n` read from the card into a free slot.
    fn ctl_read(
        &mut self,
        p: PartId,
        n: SoundName,
        want: Read,
        was: Option<Read>,
        s: &mut dyn Store,
        r: &Ready,
    ) -> Attach {
        let i = p.index();
        let pool = self.cc.split().1;
        let k = pool.free_for(p);
        let read = {
            let MapPool { maps, buf, .. } = &mut *pool;
            ctl::load(s, r, &n, buf, &mut maps[k.get()])
        };
        if let Err(LoadError::Store(StoreError::Busy)) = read {
            return Attach::Busy;
        }
        let bit = 1 << i;
        let c = &mut self.cc.ui().ctl;
        if let Err(LoadError::Missing) = read
            && c.found & bit != 0
            && was.is_some_and(|w| w.name == want.name)
        {
            self.project.set_controller(p, None);
            return Attach::Read;
        }
        c.found = c.found & !bit | if read.is_ok() { bit } else { 0 };
        c.read[i] = Some(want);
        let pool = self.cc.split().1;
        let generation = match read {
            Ok(_) => ctl::generation(s, r, &n, &mut pool.buf).ok().flatten(),
            Err(_) => None,
        };
        pool.held[k.get()] = read.is_ok().then_some(Held {
            name: n,
            saves: want.saves,
            dirty: false,
            generation,
        });
        pool.at[i] = read.is_ok().then_some(k);
        self.reseat(p);
        Attach::Read
    }

    /// One pass of card work (`ctl_due`): the job, else a map's write, else
    /// one Part's read, else the listing. Another card in the slot reads
    /// every map again. No card (`None`): a Part shares a map another
    /// holds, else plays none; the job dropped and the listing empty, so no
    /// pass mounts again for them. The door's `ctl_work`.
    // Out of line: the editor's wrappers (`ed_cue::ctl_due`, `ctl_work`)
    // call it, and it stays in the MIDI UI's group.
    #[inline(never)]
    pub(in crate::ui) fn ctl_work_in(&mut self, s: &mut dyn Store, r: Option<&Ready>) {
        let Some(r) = r else {
            let saves = self.cc.ui().ctl.saves;
            for p in PartId::ALL {
                let want = self.ctl_want(p, saves);
                if self.cc.ui().ctl.read[p.index()] != Some(want) {
                    self.ctl_attach(p, want, None);
                }
            }
            let c = &mut self.cc.ui().ctl;
            (c.job, c.list, c.listed, c.more) = (None, [None; MAX_MAPS], true, false);
            c.puts = crate::midi_map::maps_put();
            c.no_card = true;
            return;
        };
        let c = &mut self.cc.ui().ctl;
        c.no_card = false;
        let puts = crate::midi_map::maps_put();
        let swapped = c.vol.replace(r.volume()).is_some_and(|v| v != r.volume());
        if swapped {
            // Another card: its maps are new reads, never a removal.
            c.found = 0;
        }
        if swapped || c.puts != puts {
            c.puts = puts;
            c.saves = c.saves.wrapping_add(1);
            c.listed = false;
        }
        if let Some(j) = self.cc.ui().ctl.job.take() {
            return self.ctl_job(s, r, j);
        }
        // An edited map's card copy, one a pass, before any read.
        let pool = self.cc.split().1;
        if let Some((k, n)) = pool.dirty() {
            let was = pool.held[k].and_then(|h| h.generation);
            let MapPool {
                maps, buf, held, ..
            } = &mut *pool;
            // A map gone from the card since it was read is never written
            // back (FILE NOT FOUND); one put over it since (a console
            // `put`, another generation) is the card's: the edit gives way.
            let got = match ctl::generation(s, r, &n, buf) {
                Ok(Some(g)) if was.is_none_or(|w| w == g) => ctl::save(s, r, &n, buf, &maps[k])
                    .map(|()| ctl::generation(s, r, &n, buf).ok().flatten()),
                Ok(Some(_)) => Ok(None),
                Ok(None) => Err(SaveError::Store(StoreError::NotFound)),
                Err(LoadError::Store(e)) => Err(SaveError::Store(e)),
                Err(_) => Err(SaveError::Store(StoreError::NotFound)),
            };
            if let Err(SaveError::Store(StoreError::Busy)) = got {
                return;
            }
            if let Some(h) = &mut held[k] {
                h.dirty = false;
                h.generation = got.ok().flatten();
            }
            if let Err(e) = got {
                self.error(Line::new(save_words(e)));
            }
            return;
        }
        let saves = self.cc.ui().ctl.saves;
        for p in PartId::ALL {
            let want = self.ctl_want(p, saves);
            if self.cc.ui().ctl.read[p.index()] == Some(want) {
                continue;
            }
            match self.ctl_attach(p, want, Some((&mut *s, r))) {
                Attach::NoRead => {}
                Attach::Read | Attach::Busy => return,
            }
        }
        if self.screen() == Some(super::super::settings::Screen::MidiMap) {
            let (ui, pool) = self.cc.split();
            let c = &mut ui.ctl;
            c.list = [None; MAX_MAPS];
            let got = ctl::list(s, r, &mut pool.buf, &mut c.list);
            c.more = matches!(got, Ok((_, true)));
            c.listed = !matches!(got, Err(StoreError::Busy));
        }
    }
}

/// `a` and `b` hold the same rows, compared by their codes (`page::same`)
/// and targets: no `Input` equality instance, which bank 1 would hold.
#[cfg(feature = "midi-map")]
#[inline(always)]
pub(in crate::ui) fn same_row(a: &Binding, b: &Binding) -> bool {
    a.target == b.target && super::page::same(a, b)
}

/// `a` and `b`, two seat lists, alike row for row.
#[cfg(feature = "midi-map")]
fn same_rows(a: &MidiMap, b: &MidiMap) -> bool {
    let (a, b) = (a.entries(), b.entries());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if !same_row(&a[i], &b[i]) {
            return false;
        }
        i += 1;
    }
    true
}

/// The Part's row `b` is shadowed by one of `own`'s on its control. A
/// plain loop: an iterator adaptor's instance, named by its closure, is
/// placed beside it and can be left out of line where a caller isn't.
#[inline(always)]
pub fn shadowed(own: &MidiMap, b: &Binding) -> bool {
    let e = own.entries();
    let mut i = 0;
    while i < e.len() {
        if e[i].input.same_control(&b.input) {
            return true;
        }
        i += 1;
    }
    false
}

#[cfg(all(test, feature = "midi-map"))]
mod tests {
    use super::*;
    use crate::addr::{BlockRef, ParamAddr};
    use crate::midi_map::{Input, Mappable};
    use crate::params::FilterParams;

    fn row(cc: u8) -> Binding {
        let t = ParamAddr::new(BlockRef::Filter, FilterParams::CUTOFF);
        let mut m = MidiMap::EMPTY;
        m.learn(Input::cc(cc).unwrap(), Mappable::new(t).unwrap())
            .unwrap();
        m.entries()[0]
    }

    /// The editor's rename carries its map's mark in the job, the last
    /// variant, and the job is no wider for it than a drop.
    #[test]
    fn a_marked_rename_is_a_job_no_wider_than_a_drop() {
        let p = PartId::ALL[0];
        let was = MapMark::of(SoundName::new("EC4").unwrap());
        let to = SoundName::new("YOURS").unwrap();
        let j = CtlJob::RenameOf(p, to, was);
        assert!(matches!(j, CtlJob::RenameOf(q, n, m) if q == p && n == to && m == was));
        assert_eq!(
            core::mem::size_of::<CtlJob>(),
            core::mem::size_of_val(&CtlJob::Drop(p, row(21)))
        );
    }
}
