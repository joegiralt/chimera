// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::store::{ByteSink, StoreError};

use crate::dsp::drum::types::Kit;
use crate::midi_map::KeptMap;
use crate::preset::Sound;
use crate::storage::{RecordWriter, encode_sound, records_crc};

use super::super::arena::{ArenaWriter, Cost, Shift};
use super::super::ids::SlotId;
use super::{EncodedSound, Index, NAME_LEN, PoolFull, SoundEntry};

impl Index {
    #[optimize(size)]
    pub(super) fn needs_len(&self, s: SlotId, len: usize) -> Cost {
        let old = self.slots[s.index()].map_or(0, |e| Cost::of(e.len as usize).bytes());
        Cost::of(Cost::of(len).bytes().saturating_sub(old) as usize)
    }

    #[optimize(size)]
    pub(super) fn store(
        &mut self,
        arena: &mut ArenaWriter,
        s: SlotId,
        sound: &Sound,
        kept: &KeptMap,
        kit: Option<&Kit>,
    ) -> Result<(), PoolFull> {
        self.store_with(arena, s, entry_len(sound, kept, kit), |to| {
            write_entry(to, sound, kept, kit)
        })
    }

    /// `len` bytes for slot `s`, filled by `fill`.
    #[optimize(size)]
    pub(super) fn store_with(
        &mut self,
        arena: &mut ArenaWriter,
        s: SlotId,
        len: usize,
        fill: impl FnOnce(&mut [u8]),
    ) -> Result<(), PoolFull> {
        let needs = self.needs_len(s, len);
        if needs > arena.gap() {
            return Err(PoolFull {
                needs,
                free: arena.gap(),
            });
        }
        // Into the gap first, so a refusal can't cost the old Sound; only
        // a Sound that needs the old one's bytes frees them first.
        let offset = match arena.sound_alloc(len) {
            Some(at) => {
                fill(arena.bytes_mut(at, len));
                // The new entry is the lowest: the free moves it up too.
                match self.drop_entry(arena, s) {
                    Some(shift) if at < shift.from => at + shift.by,
                    _ => at,
                }
            }
            None => {
                self.drop_entry(arena, s);
                let Some(at) = arena.sound_alloc(len) else {
                    unreachable!("needs <= gap: the old Sound's bytes made room")
                };
                fill(arena.bytes_mut(at, len));
                at
            }
        };
        debug_assert_eq!(
            EncodedSound {
                bytes: arena.bytes(offset, len),
            }
            .check(),
            Ok(()),
            "encode_sound wrote a Sound it refuses"
        );
        self.slots[s.index()] = Some(SoundEntry {
            offset,
            len: len as u32,
        });
        self.bump(s);
        Ok(())
    }

    /// Frees the slot's bytes; the Sounds below move up over them, as the
    /// shift says.
    #[optimize(size)]
    pub(super) fn drop_entry(&mut self, arena: &mut ArenaWriter, s: SlotId) -> Option<Shift> {
        let e = self.slots[s.index()].take()?;
        let shift = arena.sound_free(e.offset, e.len as usize);
        for x in self.slots.iter_mut().flatten() {
            if x.offset < shift.from {
                x.offset += shift.by;
            }
        }
        Some(shift)
    }

    #[optimize(size)]
    pub(super) fn bump(&mut self, s: SlotId) {
        let g = &mut self.gens[s.index()];
        *g = g.wrapping_add(1);
    }
}

/// `sound`'s name and records into `to`, which is its `entry_len`.
#[optimize(size)]
fn write_entry(to: &mut [u8], sound: &Sound, kept: &KeptMap, kit: Option<&Kit>) {
    let (name, records) = to.split_at_mut(NAME_LEN);
    name.copy_from_slice(&sound.name.padded());
    let mut w = Fill(records);
    let wrote = encode_entry(sound, kept, kit, &mut RecordWriter::over(&mut w));
    debug_assert!(wrote.is_ok() && w.0.is_empty(), "the count's length");
}

/// The bytes `sound` takes in the pool: its name, then its records, and
/// `kept`'s while it has no map.
#[optimize(size)]
pub(crate) fn entry_len(sound: &Sound, kept: &KeptMap, kit: Option<&Kit>) -> usize {
    let mut n = Count(0);
    // `Count::put` is never Err.
    let _ = encode_entry(sound, kept, kit, &mut RecordWriter::over(&mut n));
    NAME_LEN + n.0
}

/// `encode_sound`, then the Part's kept map record while the Sound has no
/// map, as `put_part` writes it (private #815).
#[optimize(size)]
fn encode_entry(
    sound: &Sound,
    kept: &KeptMap,
    kit: Option<&Kit>,
    w: &mut RecordWriter<'_>,
) -> Result<(), StoreError> {
    encode_sound(sound, w)?;
    if sound.map.is_empty() {
        crate::midi_in::put_kept(kept, w)?;
    }
    put_entry_kit(sound, kit, w)
}

/// A DRUM Sound's kit, last in its entry (ADR 0391); closed, none.
#[optimize(size)]
fn put_entry_kit(
    sound: &Sound,
    kit: Option<&Kit>,
    w: &mut RecordWriter<'_>,
) -> Result<(), StoreError> {
    if let Some(drum_kit) = kit.filter(|_| sound.engine() == crate::params::EngineType::Drum) {
        super::super::KitDoor::put(drum_kit, w)?;
    }
    Ok(())
}

/// The CRC of the kit records `sound` and `kit` would store: an entry
/// holding them has this `EncodedSound::kit_crc`.
#[optimize(size)]
pub(crate) fn entry_kit_crc(sound: &Sound, kit: Option<&Kit>) -> u32 {
    records_crc(&[], |w| put_entry_kit(sound, kit, w))
}

/// Counts bytes, keeping none.
struct Count(usize);

impl ByteSink for Count {
    #[optimize(size)]
    fn put(&mut self, b: &[u8]) -> Result<(), StoreError> {
        self.0 += b.len();
        Ok(())
    }
}

/// Fills a slice front to back; `Full` past its end.
struct Fill<'a>(&'a mut [u8]);

impl ByteSink for Fill<'_> {
    #[optimize(size)]
    fn put(&mut self, b: &[u8]) -> Result<(), StoreError> {
        if b.len() > self.0.len() {
            return Err(StoreError::Full);
        }
        let (head, rest) = core::mem::take(&mut self.0).split_at_mut(b.len());
        head.copy_from_slice(b);
        self.0 = rest;
        Ok(())
    }
}
