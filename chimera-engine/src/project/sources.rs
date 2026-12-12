// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The pool's sources (ADR 0087): a `SourceRef` names one, the pool holds
//! its bytes, and who uses it is derived from the project when asked,
//! never stored.

use super::arena::{Cost, MAX_SOURCES};
use super::{PartId, PartSet, Project, SlotId, bounded_index};
use chimera_hal::store::VolumeId;

bounded_index!(
    /// One of the pool's source slots, and its `SourceTable` row.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    SourceId < MAX_SOURCES
);

impl SourceId {
    #[optimize(size)]
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    /// Its bit in a `SourceTable` mask.
    #[optimize(size)]
    pub const fn bit(self) -> u32 {
        1 << self.0
    }
}

const _: () = assert!(MAX_SOURCES <= u32::BITS as usize);

/// Pool sources, a bit each (`SourceId::bit`). Bank 2's door takes it by
/// value: its word is the ABI.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(transparent)]
pub struct SourceSet(u32);

impl SourceSet {
    pub const EMPTY: SourceSet = SourceSet(0);

    #[optimize(size)]
    pub const fn with(self, s: SourceId) -> SourceSet {
        SourceSet(self.0 | s.bit())
    }

    #[optimize(size)]
    pub const fn without(self, s: SourceId) -> SourceSet {
        SourceSet(self.0 & !s.bit())
    }

    #[optimize(size)]
    pub const fn contains(self, s: SourceId) -> bool {
        self.0 & s.bit() != 0
    }

    #[optimize(size)]
    pub const fn count(self) -> u8 {
        self.0.count_ones() as u8
    }

    /// Its sources, in id order.
    #[optimize(size)]
    pub fn iter(self) -> impl Iterator<Item = SourceId> {
        SourceId::ALL.into_iter().filter(move |&s| self.contains(s))
    }
}

/// Its on-disk ref lives in `storage` (a card format type), named here too.
pub use crate::storage::SourceRef;

/// A source's head in the arena, before its held bytes.
pub const SOURCE_HEAD: usize = 16;

/// Why a source the pool keeps by ref holds no bytes (private #372): what its
/// SOURCE cell says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Absence {
    /// On the card, but its file is damaged or names another source.
    Missing,
    /// On the card, but the load had no room left for it, whole or as
    /// heads (private #765): `POOL FULL`.
    NoRoom,
    /// No file for it in `/CHIMERA/TAPES`.
    NotOnCard,
    /// The card faulted reading it, or before its turn came.
    ReadFailed,
    /// Too big for the arena, and every stream row taken (slice 1 § 5.5).
    StreamsFull,
    /// Too big for the arena, and in more runs than a stream row keeps.
    Fragmented,
    /// Too big for the arena, and it can't stream: why.
    NeedsRam(super::Refusal),
    /// Too big for the arena and unsealed (copied by hand), and its
    /// samples don't hash to its name: never sealed, never streamed (ADR
    /// 0210). A whole load checks its CRC and doesn't need the seal.
    Unsealed,
}

/// A pool source: its ref and how many of its bytes the arena holds. An
/// absent one (its card file missing) holds none and costs nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceEntry {
    pub r: SourceRef,
    pub held: u32,
    /// Its head's arena offset; the held bytes follow it.
    pub(super) offset: u32,
}

impl SourceEntry {
    #[optimize(size)]
    pub fn absent(&self) -> bool {
        self.held == 0
    }

    #[optimize(size)]
    pub fn cost(&self) -> Cost {
        source_cost(self.held as usize)
    }
}

/// What source `r` with `zones` zones (`listed_zones`, 0 for a whole
/// source) takes held whole; `None` when it could never fit.
#[optimize(size)]
pub(super) fn ref_cost(r: SourceRef, zones: u8) -> Option<Cost> {
    crate::storage::held_len_zoned(r, zones)
        .filter(|&n| n <= super::arena::ARENA_BYTES)
        .map(source_cost)
}

/// What `held` bytes take: none when absent, else the head and the bytes.
#[optimize(size)]
pub(super) fn source_cost(held: usize) -> Cost {
    if held == 0 {
        Cost::default()
    } else {
        Cost::of(SOURCE_HEAD + held)
    }
}

/// Who resolves to a source: Parts, and pool Sounds a bit per `SlotId`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Users {
    pub parts: PartSet,
    pub sounds: [u64; 2],
}

impl Users {
    #[optimize(size)]
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.sounds == [0; 2]
    }

    #[optimize(size)]
    pub fn has_sound(&self, s: SlotId) -> bool {
        self.sounds[s.index() / 64] & 1 << (s.index() % 64) != 0
    }

    #[optimize(size)]
    fn with_sound(mut self, s: SlotId) -> Users {
        self.sounds[s.index() / 64] |= 1 << (s.index() % 64);
        self
    }

    #[optimize(size)]
    fn without_sound(mut self, s: SlotId) -> Users {
        self.sounds[s.index() / 64] &= !(1 << (s.index() % 64));
        self
    }
}

/// The Parts and pool Sounds whose `SourceRef` is source `s`'s: none for
/// an empty slot.
#[optimize(size)]
pub fn source_users(p: &Project, s: SourceId) -> Users {
    let Some(e) = p.pool.source(s) else {
        return Users::default();
    };
    let mut u = Users::default();
    for part in PartId::ALL {
        if p.part(part).sound.source_ref() == Some(e.r) {
            u.parts = u.parts.with(part);
        }
    }
    for slot in SlotId::ALL {
        if p.pool.get(slot).and_then(|x| x.source_ref()) == Some(e.r) {
            u = u.with_sound(slot);
        }
    }
    u
}

/// What a purge took: the bytes it gives back, now or when a note ends,
/// and how many of its sources were still sounding (retired, not cut).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Purged {
    pub freed: Cost,
    pub retired: u8,
}

/// The unused sources: how many, and what they hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unused {
    pub count: u8,
    pub cost: Cost,
}

impl Project {
    /// The sources nothing uses, absent ones included.
    #[optimize(size)]
    fn unused(&self) -> impl Iterator<Item = (SourceId, SourceEntry)> + '_ {
        SourceId::ALL.into_iter().filter_map(|s| {
            let e = self.pool.source(s)?;
            source_users(self, s).is_empty().then_some((s, e))
        })
    }

    /// PURGE UNUSED SOURCES' count, as it would run now: sources holding
    /// bytes only. An unused absent entry goes with them, but alone it is
    /// nothing to offer.
    #[optimize(size)]
    pub fn unused_sources(&self) -> Unused {
        self.unused()
            .filter(|(_, e)| !e.absent())
            .fold(Unused::default(), |u, (_, e)| Unused {
                count: u.count + 1,
                cost: u.cost + e.cost(),
            })
    }

    /// Every source nothing uses, recounted now (ADR 0087). A source in
    /// `sounding` is retired: its bytes stay pending until its note ends.
    /// The card is never touched. With none, nothing moves.
    #[optimize(size)]
    pub fn purge_unused_sources(&mut self, sounding: u32) -> Purged {
        let mut gone = [None; MAX_SOURCES];
        for (i, (s, e)) in self.unused().enumerate() {
            gone[i] = Some((s, e));
        }
        if gone[0].is_none() {
            return Purged::default();
        }
        self.bump();
        let mut out = Purged::default();
        for (s, e) in gone.into_iter().flatten() {
            out.freed = out.freed + e.cost();
            if sounding & s.bit() != 0 && !e.absent() {
                out.retired += 1;
            }
            self.pool.source_free(s);
        }
        out
    }

    /// Clearing slot `s` would leave its source with no user: that source's
    /// cost. `None` when the slot holds no ref, or another still uses it.
    #[optimize(size)]
    pub fn orphaned_by_clear(&self, s: SlotId) -> Option<Cost> {
        let r = self.pool.get(s)?.source_ref()?;
        let id = self.pool.find_source(r)?;
        if !source_users(self, id).without_sound(s).is_empty() {
            return None;
        }
        self.pool.source(id).map(|e| e.cost())
    }

    /// Stores source `r`, its `held` bytes copied into the arena (Task 9's
    /// loader; tests). An identical source already held is shared.
    #[optimize(size)]
    pub fn source_store(&mut self, r: SourceRef, held: &[u8]) -> Result<SourceId, super::PoolFull> {
        self.bump();
        self.pool.source_store(r, held)
    }

    /// Stores source `r`, its `len` held bytes written by `fill` straight
    /// into the arena, with no copy (the bench's synthetic sources). `None`
    /// when it doesn't fit, or `r` is already held.
    #[optimize(size)]
    pub fn source_write(
        &mut self,
        r: SourceRef,
        len: usize,
        fill: impl FnOnce(&mut [u8]),
    ) -> Option<SourceId> {
        self.bump();
        let s = self.pool.source_absent(r)?;
        let fill = |b: &mut [u8]| {
            fill(&mut b[..len]);
            Some(len)
        };
        self.pool.source_fill(s, len, fill).ok()?.then_some(s)
    }

    /// A card-row load's staging (`Pool::source_staging`): nothing moves,
    /// nothing is published, so the meter and the gap stay as they were.
    #[optimize(size)]
    pub fn source_staging(&mut self, len: usize) -> Option<(u32, &mut [u8])> {
        self.pool.source_staging(len)
    }

    /// The staged bytes published as source `r` (`Pool::source_commit`).
    #[optimize(size)]
    pub fn source_commit(&mut self, r: SourceRef, len: usize) -> Result<SourceId, super::PoolFull> {
        self.bump();
        self.pool.source_commit(r, len)
    }

    /// Source `r` as an absent entry, costing nothing.
    #[optimize(size)]
    pub fn source_absent(&mut self, r: SourceRef) -> Option<SourceId> {
        self.bump();
        self.pool.source_absent(r)
    }

    /// One UI pass of the sources' gated compaction (ADR 0087), waiting
    /// by the gate clock: true when a hole closed. Bumps only then, so a
    /// status cache keyed on `rev` isn't redone each frame.
    #[optimize(size)]
    pub fn sources_pass(&mut self) -> bool {
        let moved = self.pool.source_pass_timed();
        if moved {
            self.bump();
        }
        moved
    }

    /// `sources_pass`, waiting for the audio while `within` says so: tests,
    /// and the bench, which answers the gate itself.
    #[optimize(size)]
    pub fn sources_pass_with(&mut self, mut within: impl FnMut() -> bool) -> bool {
        let moved = self.pool.source_pass(&mut within);
        if moved {
            self.bump();
        }
        moved
    }

    /// The stream rows' card is `v` (private #1083): rows on another volume go
    /// (`lose_streams`), before the card IRQ reads again or a row of
    /// `v`'s goes in. True if any went.
    /// Bank 2's (`LoadDoor`): closed, nothing streams, nothing to lose.
    #[optimize(size)]
    pub fn follow_card(&mut self, v: VolumeId) -> bool {
        super::LoadDoor::with(|d| d.follow(self, v)).unwrap_or(false)
    }

    /// `follow_card`, behind the load door: inlined there, so bank 2's.
    #[inline(always)]
    pub(super) fn follow_card_in(&mut self, v: VolumeId) -> bool {
        let moved = self.pool.streams_on.is_some_and(|on| on != v);
        if moved {
            self.lose_streams();
        }
        moved
    }

    /// The card under the streamed sources changed (a mount found another
    /// volume: `follow_card`): each streamed source out of the index, so
    /// its Parts read SOURCE MISSING, and every stream row freed, so no
    /// read lands another card's blocks. A voice holding a retired source
    /// is never cut (ADR 0087); its wants go unserved.
    #[optimize(size)]
    pub fn lose_streams(&mut self) {
        let Some(reg) = self.pool.streams() else {
            return;
        };
        self.bump();
        self.pool.streams_on = None;
        for s in SourceId::ALL {
            if self.pool.source(s).is_some_and(|e| self.pool.streamed(e.r)) {
                self.pool.source_free(s);
            }
        }
        // SAFETY: every `get` reference is formed and dropped inside one
        // entry of the audio or card interrupt, both above this thread,
        // so none is live here; `clear_all` leaves the row the card IRQ
        // holds; and the pool reuses no freed id before its drain (ADR
        // 0087), so no row is rewritten under a voice that latched it.
        // On the firmware this runs with the card's fault set: `Read`, or
        // the `Moved` that `FatStore`'s mount raised before it published
        // the other card's address (`follow_card` from `recover`, or from a
        // streamed commit on that card). The IRQ starts no read then, but
        // one already in flight holds its row to its end; and a store that
        // raises no `Moved` (a host's) may call it with the IRQ live. Either
        // way a held row is left stale: no later `get` or `hold` finds it,
        // and its source's drain frees it on a later pass
        // (`drain_retired`).
        let _ = unsafe { reg.clear_all() };
    }

    /// The registry streamed sources' files go in: the shell's, lent once
    /// (a bench build's beds keep theirs).
    #[optimize(size)]
    pub fn set_streams(&mut self, r: &'static crate::stream::registry::StreamRegistry) {
        self.pool.set_streams(r);
    }

    /// The UI loop's clock in ms, which a gate waits by
    /// (`GATE_ACK_TIMEOUT_MS`).
    #[optimize(size)]
    pub fn set_gate_clock(&mut self, now_ms: fn() -> u32) {
        self.pool.set_clock(now_ms);
    }
}
