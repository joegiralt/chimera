// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The project's Sounds: 128 slots of encoded Sounds in the arena (ADR
//! 0087), each with a generation that every store and clear moves, so a
//! Part can tell its slot was replaced. A Part decodes its Sound into its
//! own state; the pool keeps only the bytes.

use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use chimera_hal::store::{ByteSink, StoreError, VolumeId};

use crate::block::DiskCode;
use crate::dsp::drum::types::Kit;
use crate::midi_map::KeptMap;
use crate::name::SoundName;
use crate::params::EngineType;
use crate::preset::{MAX_SOUNDS, Sound};
use crate::storage::{
    Crc32, Event, FileError, ReadTag, RecordTag, RecordWriter, SoundCheck, encode_sound,
};

use super::arena::{ArenaWriter, Cost, MAX_SOURCES};
use super::ids::SlotId;
use super::sources::{Absence, SOURCE_HEAD, SourceEntry, SourceId, SourceRef, SourceSet};
use crate::source_table::SourceTable;
use crate::stream::registry::StreamRegistry;

mod index;
mod rehead;
mod source_ops;

pub(super) use index::entry_len;

/// How long a load waits, at least, for the voices its kill fades to let
/// go of the old sources, then for their holes to close and their slots to
/// free: two or three blocks on the chip, one 10–20 ms desktop callback.
/// A longer audio period stretches it (`drain_ms`).
pub const LOAD_DRAIN_TIMEOUT_MS: u32 = 50;

/// A load's wait: `LOAD_DRAIN_TIMEOUT_MS`, or three of the audio's
/// callback periods if longer, so a long buffer never times a load out
/// (ADR 0099).
#[optimize(size)]
fn drain_ms(table: &SourceTable) -> u32 {
    LOAD_DRAIN_TIMEOUT_MS.max(table.period_ms().saturating_mul(3))
}

/// While `ms` haven't passed on `clock`; false at once without one.
#[optimize(size)]
fn deadline(clock: Option<fn() -> u32>, ms: u32) -> impl FnMut() -> bool {
    let t0 = clock.map(|c| c());
    move || match (clock, t0) {
        (Some(c), Some(t0)) => c().wrapping_sub(t0) < ms,
        _ => false,
    }
}

/// An entry's name, padded, before its records.
const NAME_LEN: usize = 16;

/// A record's tag and length, before its payload.
const HEAD_LEN: usize = 4;

/// Why a streamed source wasn't published.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamRefused {
    Pool(PoolFull),
    /// Every stream row taken (`STREAMS FULL`), or no registry.
    Full,
    /// A row the id never let go: the registry and the pool disagree.
    Taken,
}

impl From<PoolFull> for StreamRefused {
    #[optimize(size)]
    fn from(e: PoolFull) -> Self {
        StreamRefused::Pool(e)
    }
}

/// Where a slot's bytes sit in the arena.
#[derive(Clone, Copy, Debug)]
struct SoundEntry {
    offset: u32,
    len: u32,
}

/// A store the arena had no room for: what it needed past the slot's old
/// Sound, and the gap there was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolFull {
    pub needs: Cost,
    pub free: Cost,
}

/// Only `project` stores or clears, so only it moves a generation:
///
/// ```compile_fail,E0624
/// use chimera_engine::preset::Sound;
/// use chimera_engine::project::{Pool, SlotId};
/// fn f(pool: &mut Pool, s: SlotId, sound: Sound) {
///     let _ = pool.store(s, &sound, &chimera_engine::midi_map::KeptMap::EMPTY);
/// }
/// ```
pub struct Pool {
    index: Index,
    sources: Sources,
    /// What a gate waits by, in ms: the UI loop's clock. None in tests.
    clock: Option<fn() -> u32>,
    /// Factory Sounds the last NEW skipped, until the UI says so.
    pub(in crate::project) new_skipped: u8,
    arena: ArenaWriter,
    /// A load's slot, decoded whole before it is encoded in: here, in
    /// AXI, not on the stack. Nothing reads it but the load.
    scratch: Sound,
    /// The scratch's map record a closed door left unread, for its slot
    /// (private #862).
    scratch_kept: KeptMap,
    /// Moved by every hand-out of the scratch to a writer (ADR 0305): a
    /// library read's `ReadPart` adopts only at the epoch it read at.
    scratch_epoch: u16,
    /// The volume the stream rows' files are on; `None` with none (private #1083).
    pub(in crate::project) streams_on: Option<VolumeId>,
}

/// A source slot.
#[derive(Clone, Copy, Debug)]
enum SrcSlot {
    Empty,
    /// Held: its bytes in the arena, its row published.
    Live(SourceEntry),
    /// Kept by ref with no bytes (its card file missing, damaged, too big,
    /// or unread), costing nothing; why, for its SOURCE cell (private #372).
    Absent(SourceRef, Absence),
    /// Out of the index, its row still live until its hole compacts: a
    /// voice may hold it (ADR 0087's retirement).
    Retired {
        offset: u32,
    },
    /// Its bytes gone and its row empty: free once no voice holds it, two
    /// blocks after audio block `since` began.
    Draining {
        since: u32,
    },
}

/// The source slots and their generations.
struct Sources {
    slots: [SrcSlot; MAX_SOURCES],
    gens: [u16; MAX_SOURCES],
    /// Ids whose stream row a failed publish couldn't free (a stale
    /// ring's card read held it): freed by `drain_retired`, the id kept
    /// from `free_source` till then.
    owed: SourceSet,
}

/// Where each slot's bytes sit, and its generation.
struct Index {
    slots: [Option<SoundEntry>; MAX_SOUNDS],
    gens: [u16; MAX_SOUNDS],
}

// `init_in_place` writes each field: a new one fails to build here first.
crate::in_place::field_list!(Pool => Pool { index, sources, clock, new_skipped, arena, scratch, scratch_kept, scratch_epoch, streams_on });
crate::in_place::field_list!(Index => Index { slots, gens });

/// What `Pool::store_scratch` stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stored {
    /// The Sound and its kit, if it has one.
    Whole,
    /// The Sound alone: its kit didn't fit (ADR 0391), a lossy load.
    KitDropped,
}

impl Pool {
    /// Empty, every generation 0, built in place: no `Pool` passes
    /// through the stack. The arena's Sounds are dropped; its sources stay.
    #[optimize(size)]
    pub fn init_in_place(slot: &mut MaybeUninit<Pool>, mut arena: ArenaWriter) -> &mut Pool {
        arena.sounds_clear();
        let p = slot.as_mut_ptr();
        // SAFETY: `p` is valid and unaliased; every field (`field_list!`
        // above names them: the index's slots and generations, the
        // sources, the clock, the skip count, the arena and the scratch and
        // its kept record) is
        // written once before `assume_init_mut`.
        unsafe {
            let slots = addr_of_mut!((*p).index.slots).cast::<Option<SoundEntry>>();
            for i in 0..MAX_SOUNDS {
                slots.add(i).write(None);
            }
            addr_of_mut!((*p).index.gens).write([0; MAX_SOUNDS]);
            addr_of_mut!((*p).sources).write(Sources {
                slots: [SrcSlot::Empty; MAX_SOURCES],
                gens: [0; MAX_SOURCES],
                owed: SourceSet::EMPTY,
            });
            addr_of_mut!((*p).clock).write(None);
            addr_of_mut!((*p).new_skipped).write(0);
            addr_of_mut!((*p).arena).write(arena);
            // Built by value, left to the optimiser to write in
            // place (`neutral_params` returns its snapshot whole);
            // stack-check guards the frame.
            addr_of_mut!((*p).scratch).write(Sound::neutral(EngineType::Algo));
            addr_of_mut!((*p).scratch_kept).write(KeptMap::EMPTY);
            addr_of_mut!((*p).scratch_epoch).write(0);
            addr_of_mut!((*p).streams_on).write(None);
            slot.assume_init_mut()
        }
    }

    #[optimize(size)]
    pub fn get(&self, s: SlotId) -> Option<EncodedSound<'_>> {
        let e = self.index.slots[s.index()]?;
        Some(EncodedSound {
            bytes: self.arena.bytes(e.offset, e.len as usize),
        })
    }

    #[optimize(size)]
    pub fn generation(&self, s: SlotId) -> u16 {
        self.index.gens[s.index()]
    }

    /// Slot `s`'s entry cut to its name and a record's head: it no
    /// longer decodes, as the bytes of a damaged arena wouldn't.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    #[optimize(size)]
    pub fn cut_for_test(&mut self, s: SlotId) {
        if let Some(e) = self.index.slots[s.index()].as_mut() {
            e.len = e.len.min((NAME_LEN + HEAD_LEN - 1) as u32);
        }
    }

    #[optimize(size)]
    pub fn first_free(&self) -> Option<SlotId> {
        SlotId::ALL
            .into_iter()
            .find(|s| self.index.slots[s.index()].is_none())
    }

    #[optimize(size)]
    pub fn sound_count(&self) -> usize {
        self.index.slots.iter().filter(|s| s.is_some()).count()
    }

    /// The arena's bytes in use: Sounds and sources.
    #[optimize(size)]
    pub fn used(&self) -> Cost {
        self.arena.used()
    }

    /// The gap: what an add may take.
    #[optimize(size)]
    pub fn free(&self) -> Cost {
        self.arena.gap()
    }

    #[optimize(size)]
    pub fn fits(&self, c: Cost) -> bool {
        c <= self.free()
    }

    /// The meter's parts: Sounds, live sources, pending holes. They sum
    /// to `used`.
    #[optimize(size)]
    pub fn split(&self) -> (Cost, Cost, Cost) {
        let (sounds, pending) = (self.arena.sounds(), self.arena.pending());
        let sources = self.used().bytes() - sounds.bytes() - pending.bytes();
        (sounds, Cost::of(sources as usize), pending)
    }

    #[optimize(size)]
    pub fn source_count(&self) -> usize {
        self.arena.source_count()
    }

    /// The bytes the sources hold, pending holes included. Tests only: the
    /// meter reads `split`.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    #[optimize(size)]
    pub fn source_used(&self) -> Cost {
        Cost::of((self.used().bytes() - self.arena.sounds().bytes()) as usize)
    }

    /// The arena's gap lent as scratch: the boot's card sweep keeps its
    /// reachability bitmap here (ADR 0094). Only while no source is
    /// published, so nothing the audio reads sits near it.
    #[optimize(size)]
    pub fn sweep_scratch(&mut self) -> &mut [u8] {
        assert!(
            self.arena.source_count() == 0 && self.arena.pending().bytes() == 0,
            "a source is published"
        );
        self.arena.gap_mut()
    }

    /// The audio's view of the arena.
    #[optimize(size)]
    pub fn table(&self) -> &'static SourceTable {
        self.arena.table()
    }

    /// Source slot `s`, if it holds a source (absent included).
    #[optimize(size)]
    pub fn source(&self, s: SourceId) -> Option<SourceEntry> {
        match self.sources.slots[s.index()] {
            SrcSlot::Live(e) => Some(e),
            SrcSlot::Absent(r, _) => Some(SourceEntry {
                r,
                held: 0,
                offset: 0,
            }),
            SrcSlot::Empty | SrcSlot::Retired { .. } | SrcSlot::Draining { .. } => None,
        }
    }

    #[optimize(size)]
    pub fn source_generation(&self, s: SourceId) -> u16 {
        self.sources.gens[s.index()]
    }

    /// The source `r` resolves to.
    #[optimize(size)]
    pub fn find_source(&self, r: SourceRef) -> Option<SourceId> {
        SourceId::ALL
            .into_iter()
            .find(|&s| self.source(s).is_some_and(|e| e.r == r))
    }

    /// Source `r` as the audio reads it; `None` when the pool doesn't hold
    /// it (an absent one's empty bytes don't read).
    #[optimize(size)]
    pub fn source_view(
        &self,
        r: SourceRef,
    ) -> Option<crate::dsp::tape_engine::read::SourceView<'_>> {
        let e = self.source(self.find_source(r)?)?;
        crate::dsp::tape_engine::read::SourceView::new(self.entry_bytes(e))
    }

    /// `e`'s held bytes, past its head.
    #[optimize(size)]
    fn entry_bytes(&self, e: SourceEntry) -> &[u8] {
        self.arena
            .bytes(e.offset + SOURCE_HEAD as u32, e.held as usize)
    }

    /// Source `r` is held as heads, the rest streamed (slice 1 § 5.3).
    #[optimize(size)]
    pub fn streamed(&self, r: SourceRef) -> bool {
        self.find_source(r)
            .and_then(|s| self.source(s))
            .map(|e| self.entry_bytes(e))
            .and_then(crate::dsp::tape_engine::read::Descriptor::from_bytes)
            .is_some_and(|d| d.is_streamed())
    }

    /// Source `r`'s held bytes; `None` when the pool doesn't hold them.
    #[optimize(size)]
    pub fn held(&self, r: SourceRef) -> Option<&[u8]> {
        let e = self.source(self.find_source(r)?).filter(|e| !e.absent())?;
        Some(self.entry_bytes(e))
    }

    /// The registry streamed sources' files go in (slice 1 § 5.5).
    #[optimize(size)]
    pub fn streams(&self) -> Option<&'static StreamRegistry> {
        self.arena.streams()
    }

    /// What storing `sound`, and `kit` if DRUM, in `s` takes from the gap:
    /// its cost less the slot's old Sound's.
    #[optimize(size)]
    pub fn needs(&self, s: SlotId, sound: &Sound, kit: Option<&Kit>) -> Cost {
        self.index
            .needs_len(s, entry_len(sound, &KeptMap::EMPTY, kit))
    }

    /// `needs` for a Sound already counted at `len` bytes.
    #[optimize(size)]
    pub(super) fn needs_len(&self, s: SlotId, len: usize) -> Cost {
        self.index.needs_len(s, len)
    }

    /// Encodes `sound` into slot `s`, over what was there, with `kept` when
    /// it has no map (`entry_len`). Refused, with nothing moved, when it
    /// won't fit even with the old Sound's bytes given back.
    #[optimize(size)]
    pub(in crate::project) fn store(
        &mut self,
        s: SlotId,
        sound: &Sound,
        kept: &KeptMap,
        kit: Option<&Kit>,
    ) -> Result<(), PoolFull> {
        self.index.store(&mut self.arena, s, sound, kept, kit)
    }

    /// Slot `s` takes an entry's bytes as they are: no encode. The bytes must
    /// already be valid: the compile-time blob only; anything from disk or USB
    /// goes through `store`.
    #[optimize(size)]
    pub(in crate::project) fn store_bytes(
        &mut self,
        s: SlotId,
        bytes: &[u8],
    ) -> Result<(), PoolFull> {
        self.index
            .store_with(&mut self.arena, s, bytes.len(), |to| {
                to.copy_from_slice(bytes)
            })
    }

    /// The load's scratch Sound.
    #[optimize(size)]
    pub(in crate::project) fn scratch(&mut self) -> &mut Sound {
        self.scratch_epoch = self.scratch_epoch.wrapping_add(1);
        &mut self.scratch
    }

    /// The scratch's epoch: moved by every writer since.
    #[inline(always)]
    pub(in crate::project) fn scratch_epoch(&self) -> u16 {
        self.scratch_epoch
    }

    /// The scratch Sound, as the last load left it.
    #[optimize(size)]
    pub(in crate::project) fn scratch_ref(&self) -> &Sound {
        &self.scratch
    }

    /// The scratch Sound and its kept record, for a load to write.
    #[optimize(size)]
    pub(in crate::project) fn scratch_kept(&mut self) -> (&mut Sound, &mut KeptMap) {
        self.scratch_epoch = self.scratch_epoch.wrapping_add(1);
        (&mut self.scratch, &mut self.scratch_kept)
    }

    /// The scratch's kept record, if any.
    #[optimize(size)]
    pub(in crate::project) fn scratch_record(&self) -> bool {
        self.scratch_kept.get().is_some()
    }

    /// What the scratch's kept record adds to its entry, in arena bytes.
    #[inline(never)]
    #[optimize(size)]
    pub(in crate::project) fn scratch_record_cost(&self) -> u32 {
        let len = |k| Cost::of(entry_len(&self.scratch, k, None)).bytes();
        len(&self.scratch_kept) - len(&KeptMap::EMPTY)
    }

    /// `store` of the scratch Sound: with its kept record if `keep` and `kit`;
    /// then without the record (a budget counts the Sound alone); then, a
    /// kit given, without it, the Sound kept. Each attempt differs from the
    /// one before.
    #[inline(never)]
    #[optimize(size)]
    pub(in crate::project) fn store_scratch(
        &mut self,
        s: SlotId,
        keep: bool,
        kit: Option<&Kit>,
    ) -> Result<Stored, PoolFull> {
        // Attempt 0: the kept record and the kit; 1: the kit; 2: the Sound
        // alone. One that would repeat the last (no record to keep, no kit to
        // drop) is skipped.
        let mut stored = Ok(Stored::Whole);
        for attempt in 0_u8..3_u8 {
            if (attempt == 0_u8 && !keep) || (attempt == 2_u8 && kit.is_none()) {
                continue;
            }
            let kept = if attempt == 0_u8 {
                &self.scratch_kept
            } else {
                &KeptMap::EMPTY
            };
            let with = kit.filter(|_| attempt < 2_u8);
            stored = self
                .index
                .store(&mut self.arena, s, &self.scratch, kept, with)
                .map(|()| {
                    if attempt == 2_u8 {
                        Stored::KitDropped
                    } else {
                        Stored::Whole
                    }
                });
            if stored.is_ok() {
                break;
            }
        }
        stored
    }

    /// Moves the scratch's epoch, as every scratch writer does: a library
    /// read's pending adopt then refuses. For a writer of the scratch kit.
    #[inline(always)]
    pub(in crate::project) fn touch_scratch(&mut self) {
        self.scratch_epoch = self.scratch_epoch.wrapping_add(1);
    }

    /// Moves the generation even when the slot is already empty.
    #[optimize(size)]
    pub(in crate::project) fn clear(&mut self, s: SlotId) {
        self.index.drop_entry(&mut self.arena, s);
        self.index.bump(s);
    }

    /// Every slot cleared at once: a load or NEW about to refill.
    #[optimize(size)]
    pub(in crate::project) fn clear_all(&mut self) {
        self.arena.sounds_clear();
        self.index.slots = [None; MAX_SOUNDS];
        for s in SlotId::ALL {
            self.index.bump(s);
        }
    }
}

/// Compares what it is given with `expect`, front to back; stops at the
/// first difference.
struct Same<'a> {
    expect: &'a [u8],
}

impl ByteSink for Same<'_> {
    #[optimize(size)]
    fn put(&mut self, b: &[u8]) -> Result<(), StoreError> {
        match self.expect.strip_prefix(b) {
            Some(rest) => {
                self.expect = rest;
                Ok(())
            }
            None => Err(StoreError::Full),
        }
    }
}

/// A slot's Sound as the pool holds it: the padded name, then the records
/// `encode_sound` wrote. A Part decodes it; nothing else needs a `Sound`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EncodedSound<'a> {
    bytes: &'a [u8],
}

impl<'a> EncodedSound<'a> {
    /// `bytes` as an entry: padded name, then records.
    #[optimize(size)]
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    /// The records alone, as `encode_sound` wrote them.
    #[optimize(size)]
    pub(crate) fn records(&self) -> &'a [u8] {
        self.bytes.get(NAME_LEN..).unwrap_or_default()
    }

    /// `records()` split at its kit's: the Sound's, then the kit's if any.
    #[inline(never)]
    #[optimize(size)]
    pub(in crate::project) fn split_kit(&self) -> (&'a [u8], Option<&'a [u8]>) {
        let records = self.records();
        let mut at = 0;
        while let Some(&[t0, t1, l0, l1]) = records.get(at..at + 4) {
            if RecordTag::is_kit_code(u16::from_le_bytes([t0, t1])) {
                let (sound, kit) = records.split_at(at);
                return (sound, Some(kit));
            }
            at += 4 + usize::from(u16::from_le_bytes([l0, l1]));
        }
        (records, None)
    }
}

impl EncodedSound<'_> {
    #[optimize(size)]
    pub fn name(&self) -> SoundName {
        <&[u8; NAME_LEN]>::try_from(&self.bytes[..NAME_LEN])
            .ok()
            .and_then(|n| SoundName::from_padded(n).ok())
            .unwrap_or_else(Sound::init_name)
    }

    /// From the first record, `Engine`, which `encode_sound` writes first.
    #[optimize(size)]
    pub fn engine(&self) -> EngineType {
        self.bytes
            .get(NAME_LEN + HEAD_LEN)
            .and_then(|&c| EngineType::from_disk_code(c))
            .unwrap_or(EngineType::Algo)
    }

    #[optimize(size)]
    pub fn cost(&self) -> Cost {
        Cost::of(self.bytes.len())
    }

    /// `sound_crc` of the Sound decoded: the same bytes, hashed. Closed,
    /// a map record isn't the Sound's: it isn't hashed (private #862); nor
    /// is a kit's ever (`kit_crc`). Out of line: bank 1 holds every caller.
    #[inline(never)]
    #[optimize(size)]
    pub fn crc(&self) -> u32 {
        // One copy of the CRC's loop, not one a call site.
        #[inline(never)]
        #[optimize(size)]
        fn hash(c: &mut Crc32, b: &[u8]) {
            c.update(b);
        }
        let b = self
            .bytes
            .get(..NAME_LEN + self.split_kit().0.len())
            .unwrap_or(self.bytes);
        let mut c = Crc32::new();
        let closed = !crate::midi_in::map_codec_open();
        let (mut at, mut from) = (NAME_LEN, 0);
        while let Some(&[t0, t1, l0, l1]) = b.get(at..at + 4) {
            let end = (at + 4 + usize::from(u16::from_le_bytes([l0, l1]))).min(b.len());
            if closed && matches!(u16::from_le_bytes([t0, t1]), 0x001E | 0x001F) {
                hash(&mut c, &b[from..at]);
                from = end;
            }
            at = end;
        }
        hash(&mut c, &b[from..]);
        c.finish()
    }

    /// Its `SourceRef` record's, if it has one.
    #[optimize(size)]
    pub fn source_ref(&self) -> Option<SourceRef> {
        let mut found = None;
        let _ = self.each(|e| {
            if let Event::Record(ReadTag::Known(RecordTag::SourceRef), p) = e {
                found = SourceRef::from_bytes(p);
            }
            Ok(())
        });
        found
    }

    /// The bytes, name first.
    #[optimize(size)]
    pub fn bytes(&self) -> &[u8] {
        self.bytes
    }

    /// `s` encodes to these bytes: a Part on this Sound is Clean. With
    /// bank 2 closed no map is written (spec § 6.4), so a last map record
    /// left over matches: closed, nothing edits a map.
    #[optimize(size)]
    pub fn matches(&self, s: &Sound) -> bool {
        let (name, records) = self.bytes.split_at(NAME_LEN);
        // The kit's records, last, are weighed by `KitDoor::seen` (ADR 0391).
        let records = records.get(..self.split_kit().0.len()).unwrap_or(records);
        if name != s.name.padded() {
            return false;
        }
        let mut same = Same { expect: records };
        encode_sound(s, &mut RecordWriter::over(&mut same)).is_ok()
            && match same.expect {
                [] => true,
                [t0, t1, l0, l1, rest @ ..] => {
                    !crate::midi_in::map_codec_open()
                        && matches!(u16::from_le_bytes([*t0, *t1]), 0x001E | 0x001F)
                        && usize::from(u16::from_le_bytes([*l0, *l1])) == rest.len()
                }
                _ => false,
            }
    }

    /// Its map record onto `k`, if bank 2's closed door leaves it unread
    /// (private #815).
    #[optimize(size)]
    pub(in crate::project) fn keep_map(&self, k: &mut KeptMap) {
        let _ = self.each(|e| {
            if let Event::Record(ReadTag::Known(t), p) = e {
                crate::midi_in::keep_map(k, t, p);
            }
            Ok(())
        });
    }

    /// Checks, then decodes onto `s`: a refusal leaves `s` as it was.
    #[optimize(size)]
    pub fn decode_into(&self, s: &mut Sound) -> Result<(), FileError> {
        self.check()?;
        let mut c = SoundCheck::begin(Some(self.name()));
        self.each(|e| c.step(e, Some(&mut *s)))?;
        c.finish(Some(s))
    }

    /// The Sound, decoded (host tests).
    #[cfg(any(test, feature = "test-support"))]
    #[optimize(size)]
    pub fn to_sound(&self) -> Sound {
        let mut s = Sound::neutral(EngineType::Algo);
        self.decode_into(&mut s).expect("the pool's bytes decode");
        s
    }

    #[optimize(size)]
    fn check(&self) -> Result<(), FileError> {
        let mut c = SoundCheck::begin(Some(self.name()));
        self.each(|e| c.step(e, None))?;
        c.finish(None)
    }

    /// Each record, in order.
    #[optimize(size)]
    fn each(&self, mut f: impl FnMut(Event<'_>) -> Result<(), FileError>) -> Result<(), FileError> {
        let mut r = self.split_kit().0;
        while let [t0, t1, l0, l1, rest @ ..] = r {
            let len = usize::from(u16::from_le_bytes([*l0, *l1]));
            let tag = RecordTag::from_code(u16::from_le_bytes([*t0, *t1]));
            let (Some(tag), Some(p)) = (tag, rest.get(..len)) else {
                return Err(FileError::Corrupt);
            };
            f(Event::Record(ReadTag::Known(tag), p))?;
            r = &rest[len..];
        }
        if r.is_empty() {
            Ok(())
        } else {
            Err(FileError::Corrupt)
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::dsp::drum::types::Kit;
    use crate::params::EngineType;
    use crate::preset::Sound;

    use super::super::Project;
    use super::super::test_support::set_free_to;
    use super::Stored;

    /// A scratch Sound that fits only without its kit keeps the Sound and
    /// says the kit was dropped: the load's lossy (ADR 0312, 0391).
    #[test]
    fn a_scratch_that_fits_only_without_its_kit_drops_the_kit() {
        crate::bank2::DOOR_CELL.open_host_if_linked();
        let (mut proj, _) = Project::boxed();
        *proj.pool.scratch() = Sound::init(EngineType::Drum);
        let slot = proj.pool.first_free().expect("a free slot");
        let alone = proj.pool.needs(slot, proj.pool.scratch_ref(), None);
        set_free_to(&mut proj, alone);
        let slot = proj.pool.first_free().expect("still a free slot");
        let stored = proj.pool.store_scratch(slot, false, Some(&Kit::DEFAULT));
        assert_eq!(stored, Ok(Stored::KitDropped));
        let entry = proj.pool.get(slot).expect("the Sound is stored");
        assert_eq!(entry.split_kit().1, None, "without its kit");
    }
}
