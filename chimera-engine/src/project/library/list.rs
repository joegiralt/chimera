// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::mem::MaybeUninit;
use core::ops::ControlFlow;
use core::ptr::addr_of_mut;

use chimera_hal::store::{Dir, FileName, ReadSink, Store, StoreError, VolumeId};

use super::super::store::{CardOut, MAX_LISTED, split};
use super::LibNote;
use crate::name::SoundName;
use crate::params::EngineType;
use crate::storage::{
    BuildStamp, Card, FileError, Generation, HEADER_LEN, LIB_PEEK, LibId, LibKind, Note, Peek,
    Side, lib_id, library_file, peek_library,
};

/// What a listing saw of a file: the witness `FILE CHANGED` checks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LibSeen {
    pub generation: Option<Generation>,
    pub name: Option<SoundName>,
}

/// A listed file, as the card had it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LibFile {
    pub id: LibId,
    pub vol: VolumeId,
    pub seen: LibSeen,
    /// The file's engine as the listing peeked it; `None` unknown. A
    /// load's guard reads it: a DRUM Sound brings a kit (ADR 0305).
    pub engine: Option<EngineType>,
}

/// One row: the newer readable side's name, engine and stamp, or the
/// error that left it unreadable. Its volume is the page's.
#[derive(Clone, Copy, Debug)]
pub struct LibEntry {
    pub id: LibId,
    pub seen: LibSeen,
    pub engine: Option<EngineType>,
    /// A user Sound's stamp (LIBRARY's line 3 compares it); a factory row
    /// keeps none, its line 3 the page's one set stamp. Its description is
    /// peeked for the selected row alone (`peek_note`).
    stamp: Option<BuildStamp>,
    /// That side's size.
    pub len: u32,
    pub err: Option<FileError>,
}

impl LibEntry {
    #[optimize(size)]
    pub fn stamp(&self) -> Option<BuildStamp> {
        self.stamp
    }
}

/// Which ids a page lists, and in what order: the player's newest first,
/// the factory's lowest (the curated order) first. Each by `LibId::kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shelf {
    User,
    Factory,
}

impl Shelf {
    /// `id`'s place down this shelf's pages, if it is on it.
    #[optimize(size)]
    fn rank(self, id: LibId) -> Option<u32> {
        match (self, id.kind()) {
            (Shelf::User, LibKind::User(u)) => Some(LibId::USER_MAX - u.get()),
            (Shelf::Factory, LibKind::Factory(f)) => Some(f.get()),
            _ => None,
        }
    }
}

/// Which page, in the shelf's order: the first, or the 48 just after /
/// before an id.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PageAt {
    First,
    After(LibId),
    Before(LibId),
}

/// One page of a shelf, in its order.
pub struct LibPage {
    entries: [Option<LibEntry>; MAX_LISTED],
    len: u8,
    /// A page before this one, and one after.
    pub prev: bool,
    pub next: bool,
    pub shelf: Shelf,
    /// FACTORY's set stamp: its first described row's build (a stray
    /// file from another set, as TAPE's, has no description).
    pub set_stamp: Option<BuildStamp>,
    pub vol: Option<VolumeId>,
}

// `init_in_place` writes each field: a new one fails to build here first.
crate::in_place::field_list!(LibPage => LibPage { entries, len, prev, next, shelf, set_stamp, vol });

impl LibPage {
    pub const EMPTY: LibPage = LibPage {
        entries: [None; MAX_LISTED],
        len: 0,
        prev: false,
        next: false,
        shelf: Shelf::User,
        set_stamp: None,
        vol: None,
    };

    /// `EMPTY`, written in place a row at a time: a `const` page would put
    /// its 48-row image in flash for the copy (about 3.8 KB).
    #[optimize(size)]
    pub fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        let p = slot.as_mut_ptr();
        // SAFETY: `p` comes from `slot`, so it is non-null, aligned for
        // `LibPage` and exclusively ours. `addr_of_mut!` takes each field's
        // place without making a reference, so no `&`/`&mut` to the page or
        // a field exists before `assume_init_mut`. The rows' array is
        // `[Option<LibEntry>; MAX_LISTED]`: cast to its element type it is
        // aligned, and `add(i)` for `i < MAX_LISTED` stays inside it. Every
        // field (each of the 48 rows, `len`, `prev`, `next`, `shelf`,
        // `set_stamp`, `vol`, all `field_list!` above names) is written
        // exactly once with a valid value; padding needs no init. A `const` page written whole is the safe
        // form, but it copies a 48-row image kept in flash.
        unsafe {
            let rows = addr_of_mut!((*p).entries).cast::<Option<LibEntry>>();
            for i in 0..MAX_LISTED {
                rows.add(i).write(None);
            }
            addr_of_mut!((*p).len).write(0);
            addr_of_mut!((*p).prev).write(false);
            addr_of_mut!((*p).next).write(false);
            addr_of_mut!((*p).shelf).write(Shelf::User);
            addr_of_mut!((*p).set_stamp).write(None);
            addr_of_mut!((*p).vol).write(None);
            slot.assume_init_mut()
        }
    }

    #[optimize(size)]
    pub fn entries(&self) -> &[Option<LibEntry>] {
        &self.entries[..usize::from(self.len)]
    }

    /// Only the rows `keep` takes, in order.
    #[optimize(size)]
    pub fn retain(&mut self, keep: impl Fn(&LibEntry) -> bool) {
        let len = usize::from(self.len);
        let mut n = 0;
        for i in 0..len {
            let e = self.entries[i];
            if e.as_ref().is_none_or(&keep) {
                self.entries[n] = e;
                n += 1;
            }
        }
        self.entries[n..len].fill(None);
        // At most `len`, a `u8`.
        self.len = n as u8;
    }

    #[optimize(size)]
    pub fn position(&self, id: LibId) -> Option<usize> {
        self.entries()
            .iter()
            .position(|e| e.is_some_and(|e| e.id == id))
    }

    /// `e`, a row of this page, as the file a load re-checks.
    #[optimize(size)]
    pub fn file(&self, e: &LibEntry) -> Option<LibFile> {
        Some(LibFile {
            id: e.id,
            vol: self.vol?,
            seen: e.seen,
            engine: e.engine,
        })
    }
}

/// A listed id's rank on its shelf, the id, and the sizes of its two sides.
type Sized = (u32, LibId, [Option<u32>; 2]);

/// What one directory pass found: the `MAX_LISTED` ids nearest `at`, by
/// rank ascending, with their sides' sizes.
struct Near {
    ids: [Sized; MAX_LISTED],
    len: usize,
    /// Before: keep the highest ranks. Else: keep the lowest.
    high: bool,
    /// Ids beyond the kept ones, on the far side from `at`.
    more: bool,
    /// An id on `at`'s near side or equal to it: the page before exists.
    back: bool,
}

impl Near {
    /// `at` is its id's rank (`First`'s none).
    #[optimize(size)]
    fn see(&mut self, at: PageAt, at_rank: u32, n: u32, id: LibId, side: usize, size: u32) {
        let (lo, hi) = match at {
            PageAt::First => (0, u32::MAX),
            PageAt::After(_) => (at_rank.saturating_add(1), u32::MAX),
            PageAt::Before(_) => (0, at_rank),
        };
        if !(lo..hi).contains(&n) {
            self.back |= match at {
                PageAt::After(_) => n < lo,
                PageAt::Before(_) => n >= hi,
                PageAt::First => false,
            };
            return;
        }
        match self.ids[..self.len].binary_search_by_key(&n, |s| s.0) {
            Ok(i) => self.ids[i].2[side] = Some(size),
            Err(at) => {
                let mut sizes = [None; 2];
                sizes[side] = Some(size);
                let new = (n, id, sizes);
                if self.len == MAX_LISTED {
                    self.more = true;
                    if self.high {
                        if at == 0 {
                            return;
                        }
                        self.ids.copy_within(1..at, 0);
                        self.ids[at - 1] = new;
                    } else {
                        if at == MAX_LISTED {
                            return;
                        }
                        self.ids.copy_within(at..MAX_LISTED - 1, at + 1);
                        self.ids[at] = new;
                    }
                } else {
                    self.ids.copy_within(at..self.len, at + 1);
                    self.ids[at] = new;
                    self.len += 1;
                }
            }
        }
    }
}

/// A side's first `LIB_PEEK` bytes, then a break.
struct PeekSink {
    buf: [u8; LIB_PEEK],
    len: usize,
}

impl ReadSink for PeekSink {
    #[optimize(size)]
    fn begin(&mut self, _: u32) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    #[optimize(size)]
    fn chunk(&mut self, b: &[u8]) -> ControlFlow<()> {
        let n = b.len().min(LIB_PEEK - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&b[..n]);
        self.len += n;
        if self.len == LIB_PEEK {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}

/// One side's peek; `None` when it vanished since the pass. Under a
/// header and a record it is `Truncated` with no read.
#[optimize(size)]
fn peek_side<S: Store>(
    s: &mut S,
    vol: VolumeId,
    f: FileName,
    size: u32,
) -> Result<Option<Result<Peek, FileError>>, StoreError> {
    if (size as usize) < HEADER_LEN + 4 {
        return Ok(Some(Err(FileError::Truncated)));
    }
    let mut sink = PeekSink {
        buf: [0; LIB_PEEK],
        len: 0,
    };
    match s.read(vol, f, &mut sink) {
        Ok(()) => {}
        Err(StoreError::NotFound) => return Ok(None),
        Err(StoreError::Corrupt) => return Ok(Some(Err(FileError::Truncated))),
        Err(e) => return Err(e),
    }
    Ok(Some(peek_library(&sink.buf[..sink.len], size)))
}

/// An id's row from its sides, `project::store::entry`'s rule: a side that
/// needs newer firmware is the error even beside a readable one; else the
/// newer readable side; else the first error. With it, that side's stamp,
/// which a factory row doesn't keep, and its description.
#[optimize(size)]
fn lib_entry(
    id: LibId,
    sides: [Option<(Result<Peek, FileError>, u32)>; 2],
) -> (LibEntry, Option<BuildStamp>, Option<Note>) {
    let mut best: Option<(&Peek, u32)> = None;
    let mut err = None;
    let mut nnf = false;
    for (r, len) in sides.iter().flatten() {
        match r {
            Ok(p) => {
                nnf |= p.needs_newer;
                if best.is_none_or(|(b, _)| p.generation.is_newer_than(b.generation)) {
                    best = Some((p, *len));
                }
            }
            Err(e) => {
                nnf |= *e == FileError::NeedsNewerFirmware;
                err = err.or(Some(*e));
            }
        }
    }
    let stamp = best.and_then(|(p, _)| p.stamp);
    let e = LibEntry {
        id,
        seen: LibSeen {
            generation: best.map(|(p, _)| p.generation),
            name: best.and_then(|(p, _)| p.name),
        },
        engine: best.and_then(|(p, _)| p.engine),
        stamp: match id.kind() {
            LibKind::User(_) => stamp,
            LibKind::Factory(_) => None,
        },
        len: best.map_or(0, |(_, l)| l),
        err: if nnf {
            Some(FileError::NeedsNewerFirmware)
        } else if best.is_some() {
            None
        } else {
            err
        },
    };
    (e, stamp, best.and_then(|(p, _)| p.note))
}

/// An id's row from the sides of the sizes listed: the one rule the
/// listing and a load's re-check share. A side that vanished since is
/// skipped; with neither read, no generation and no error.
#[optimize(size)]
pub(super) fn peek_pair<S: Store>(
    s: &mut S,
    vol: VolumeId,
    id: LibId,
    sizes: [Option<u32>; 2],
) -> Result<(LibEntry, Option<BuildStamp>, Option<Note>), StoreError> {
    let file = library_file(id);
    let mut sides = [None, None];
    for (i, side) in [Side::A, Side::B].into_iter().enumerate() {
        if let Some(size) = sizes[i]
            && let Some(p) = peek_side(s, vol, file.side(side), size)?
        {
            sides[i] = Some((p, size));
        }
    }
    Ok(lib_entry(id, sides))
}

/// The page of `shelf`'s Sounds at `at`, in its order, into `out` in
/// place: one directory pass, then a peek of each seen side of the kept ids.
#[optimize(size)]
pub fn list_library<S: Store>(
    card: &mut Card,
    store: &mut S,
    shelf: Shelf,
    at: PageAt,
    out: &mut LibPage,
) -> CardOut<Result<(), LibNote>> {
    out.len = 0;
    out.prev = false;
    out.next = false;
    out.shelf = shelf;
    out.set_stamp = None;
    out.vol = None;
    let at_rank = match at {
        PageAt::First => None,
        PageAt::After(x) | PageAt::Before(x) => shelf.rank(x),
    };
    // An id off the shelf names no place on it: its first page.
    let (at, at_rank) = at_rank.map_or((PageAt::First, 0), |r| (at, r));
    let run = card.run(store, |s, r| {
        let vol = r.volume();
        out.vol = Some(vol);
        let mut near = Near {
            ids: [(0, LibId::new(1).unwrap(), [None; 2]); MAX_LISTED],
            len: 0,
            high: matches!(at, PageAt::Before(_)),
            more: false,
            back: false,
        };
        match s.list(vol, Dir::Sounds, &mut |f, size| {
            if let Some(id) = lib_id(f)
                && let Some(n) = shelf.rank(id)
            {
                let side = usize::from(f.ext() == b"B");
                near.see(at, at_rank, n, id, side, size);
            }
        }) {
            Ok(()) | Err(StoreError::NotFound) => {}
            Err(e) => return Err(e.into()),
        }
        for &(_, id, sizes) in &near.ids[..near.len] {
            let (e, stamp, note) = peek_pair(s, vol, id, sizes)?;
            // The first described row's: a stray file isn't the set's.
            if out.set_stamp.is_none() && note.is_some() {
                out.set_stamp = stamp;
            }
            out.entries[usize::from(out.len)] = Some(e);
            out.len += 1;
        }
        (out.prev, out.next) = match at {
            PageAt::First => (false, near.more),
            PageAt::After(_) => (near.back, near.more),
            PageAt::Before(_) => (near.more, near.back),
        };
        Ok(())
    });
    let (out, event) = split(run);
    CardOut { out, event }
}
