// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::store::StoreError;

use crate::addr::BlockRef;
use crate::block::{Block, DiskCode};
use crate::dsp::drum::types::Kit;
use crate::dsp::fx_bus::FxParams;
use crate::hw::MAX_PARTS;
use crate::midi_map::KeptMap;
use crate::name::SoundName;
use crate::orbit::records::{encode_new_orbit, encode_orbit};
use crate::params::EngineType;
use crate::part::PartParams;
use crate::preset::Sound;
use crate::storage::{RecordBuf, RecordTag, RecordWriter, encode_block, encode_sound, records_crc};

use super::super::pool::Pool;
use super::super::sources::SourceId;
use super::super::template::NEW_PARTS;
use super::super::{EncodedSound, Origin, Part, PartId, Project, SlotId};
use super::kit::{put_kit, put_kit_sounds};
use super::{CONTEXT_LEN, FX_BLOCKS, ORIGIN_INIT, ORIGIN_SLOT, fx_block};
use crate::factory::factory_entries;

#[optimize(size)]
fn put_block(w: &mut RecordWriter<'_>, b: BlockRef, blk: &dyn Block) -> Result<(), StoreError> {
    let mut r = RecordBuf::new();
    encode_block(b, blk, None, &mut r);
    w.put(RecordTag::Block, r.as_slice())
}

#[optimize(size)]
fn put_context(
    w: &mut RecordWriter<'_>,
    tag: RecordTag,
    index: usize,
    name: SoundName,
) -> Result<(), StoreError> {
    let mut p = [0; CONTEXT_LEN];
    p[0] = index as u8;
    p[1..].copy_from_slice(&name.padded());
    w.put(tag, &p)
}

#[optimize(size)]
fn put_fx(w: &mut RecordWriter<'_>, fx: &FxParams) -> Result<(), StoreError> {
    w.put(RecordTag::Fx, &[])?;
    for b in FX_BLOCKS {
        if let Some(blk) = fx_block(fx, b) {
            put_block(w, b, blk)?;
        }
    }
    Ok(())
}

/// A pool slot: its bytes are the records `encode_sound` writes for it.
#[optimize(size)]
fn put_encoded(
    w: &mut RecordWriter<'_>,
    s: SlotId,
    sound: EncodedSound<'_>,
) -> Result<(), StoreError> {
    put_context(w, RecordTag::Slot, s.index(), sound.name())?;
    w.copy(sound.records())
}

/// `kept`: the map record a closed door left unread, written back while
/// the Sound has no map of its own (private #815).
/// Out of line, as when `put_init_part` called it too (bank 1, ADR 0198).
#[inline(never)]
#[optimize(size)]
fn put_part(
    w: &mut RecordWriter<'_>,
    i: usize,
    part: &Part,
    kept: &KeptMap,
    kit: &Kit,
) -> Result<(), StoreError> {
    put_context(w, RecordTag::Part, i, part.sound.name)?;
    encode_sound(&part.sound, w)?;
    if part.sound.map.is_empty() {
        crate::midi_in::put_kept(kept, w)?;
    }
    put_part_end(w, &part.mix, part.origin, Some(kit))
}

/// A Part's records after its Sound's: the mix, its `Origin`, then its
/// kit and its pads' sounds (`None` the default's).
#[optimize(size)]
fn put_part_end(
    w: &mut RecordWriter<'_>,
    mix: &PartParams,
    origin: Origin,
    kit: Option<&Kit>,
) -> Result<(), StoreError> {
    put_block(w, BlockRef::Part, mix)?;
    let origin = match origin {
        Origin::Slot { slot, .. } => [ORIGIN_SLOT, slot.index() as u8],
        Origin::Init(e) => [ORIGIN_INIT, e.disk_code()],
    };
    w.put(RecordTag::Origin, &origin)?;
    put_kit(w, kit)?;
    put_kit_sounds(w, kit)?;
    // Bank 2's (ADR 0372): closed, the kept bytes (`Kit::kept_variety`).
    crate::project::KitDoor::put_variety(w, kit)
}

/// The pool's source refs, absent ones included, in slot order (spec
/// § Format). A load takes them into the same slots, in the same order.
#[optimize(size)]
fn put_sources(w: &mut RecordWriter<'_>, pool: &Pool) -> Result<(), StoreError> {
    for e in SourceId::ALL.into_iter().filter_map(|s| pool.source(s)) {
        w.put(RecordTag::PoolSource, &e.r.to_bytes())?;
    }
    Ok(())
}

/// Streams `p` from live state: no copy, no buffer past one record.
#[optimize(size)]
pub fn encode_project(p: &Project, w: &mut RecordWriter<'_>) -> Result<(), StoreError> {
    put_fx(w, &p.perf.fx)?;
    put_sources(w, &p.pool)?;
    for s in SlotId::ALL {
        if let Some(sound) = p.pool.get(s) {
            put_encoded(w, s, sound)?;
        }
    }
    for (id, (part, kept)) in PartId::ALL
        .into_iter()
        .zip(p.perf.parts.iter().zip(&p.kept))
    {
        let i = id.index();
        put_part(w, i, part, kept, p.kits.kit(id))?;
        if let Some(n) = p.ctl.get(i).copied().flatten() {
            w.put(RecordTag::Controller, &n.padded())?;
        }
        if let Some(s) = part.scala() {
            // The stem, then the shown name's id (ADR 0259).
            let mut b = [0; 12];
            b[..8].copy_from_slice(&s.padded());
            b[8..].copy_from_slice(&s.id().to_le_bytes());
            w.put(RecordTag::Scala, &b)?;
        }
    }
    encode_orbit(&p.orbit, w)
}

/// NEW's records, as `encode_project` of NEW puts them, built a Sound at a
/// time: no second project in RAM (CLEAR of a file not loaded).
#[optimize(size)]
pub fn encode_new_project(w: &mut RecordWriter<'_>) -> Result<(), StoreError> {
    put_new_fx(w)?;
    put_new_slots(w)?;
    put_new_parts(w)?;
    put_new_orbit(w)
}

// NEW's FX, slot Sounds, Parts and ORBIT song each in a frame of its own,
// never nested in one (each holds its value whole): CLEAR's write is
// reached through a pointer, so its depth is charged to every pointer call
// (the stack check). The factory Sounds go as the blob's bytes, which are
// the records `encode_sound` writes for them: no Sound on the stack.
#[inline(never)]
#[optimize(size)]
fn put_new_fx(w: &mut RecordWriter<'_>) -> Result<(), StoreError> {
    put_fx(w, &FxParams::default())
}

#[inline(never)]
#[optimize(size)]
fn put_new_slots(w: &mut RecordWriter<'_>) -> Result<(), StoreError> {
    for (s, (_, bytes)) in SlotId::ALL.into_iter().zip(factory_entries()) {
        put_encoded(w, s, EncodedSound::new(bytes))?;
    }
    Ok(())
}

#[inline(never)]
#[optimize(size)]
fn put_new_parts(w: &mut RecordWriter<'_>) -> Result<(), StoreError> {
    for i in 0..MAX_PARTS {
        let new = NEW_PARTS
            .get(i)
            .and_then(|&s| Some((s, factory_entries().nth(s.index())?.1)));
        let Some((slot, bytes)) = new else {
            put_init_part(w, i)?;
            continue;
        };
        let sound = EncodedSound::new(bytes);
        put_context(w, RecordTag::Part, i, sound.name())?;
        w.copy(sound.records())?;
        let origin = Origin::Slot {
            slot,
            generation: 0,
            crc: 0,
        };
        put_part_end(w, &PartParams::for_part(i), origin, None)?;
    }
    Ok(())
}

/// A NEW Part with no factory Sound: `put_part` of `new_part`, its Sound
/// alone in a frame of its own (a whole `Part` there was a second copy
/// under the sink's pointer call, ADR 0025's stack check).
#[inline(never)]
#[optimize(size)]
fn put_init_part(w: &mut RecordWriter<'_>, i: usize) -> Result<(), StoreError> {
    let sound = Sound::init(EngineType::Algo);
    put_context(w, RecordTag::Part, i, sound.name)?;
    encode_sound(&sound, w)?;
    if sound.map.is_empty() {
        crate::midi_in::put_kept(&KeptMap::EMPTY, w)?;
    }
    put_part_end(
        w,
        &PartParams::for_part(i),
        Origin::Init(EngineType::Algo),
        None,
    )
}

#[inline(never)]
#[optimize(size)]
fn put_new_orbit(w: &mut RecordWriter<'_>) -> Result<(), StoreError> {
    encode_new_orbit(w)
}

/// The project's canonical CRC: its padded name, then `encode_project`'s
/// bytes. Content only: generations and the header don't count.
#[optimize(size)]
pub fn project_crc(p: &Project) -> u32 {
    records_crc(&p.meta.name.padded(), |w| encode_project(p, w))
}
