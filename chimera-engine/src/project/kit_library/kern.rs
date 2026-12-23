// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bank 2's side of `KitDoor` (ADR 0305; `bank2.x` links this module
//! there): a kit's library records, its CRC and its mark.

use chimera_hal::store::StoreError;

use crate::block::DiskCode;
use crate::dsp::drum::types::{Kit, KitVariety, PadId, PadSet, Tonal};
use crate::params::EngineType;
use crate::storage::{Event, FileError, ReadTag, RecordTag, RecordWriter, records_crc};

use super::super::codec::{KitRead, fill_pad_sounds, put_kit, put_kit_sounds, put_kit_variety};
use super::super::{Origin, PartFrom, PartId, PartSet, PartSource, Project, SlotId};
use super::{
    FileKit, KitBytes, KitCrc, KitEnd, KitFound, KitLanding, KitMark, KitRisk, KitScan, KitSeen,
    Ready, SavedOver,
};

/// `kit`'s records, and their CRC: the mark of what was written.
#[inline(never)]
#[optimize(size)]
pub(super) fn put(kit: &Kit, w: &mut RecordWriter<'_>) -> Result<KitCrc, StoreError> {
    put_kit(w, Some(kit))?;
    put_kit_sounds(w, Some(kit))?;
    put_kit_variety(w, Some(kit))?;
    Ok(kit_crc(Some(kit)))
}

/// `None` is `Kit::DEFAULT`'s. RANDOMIZE's base kit keys on it too
/// (`randomize::KitBase`, ADR 0372).
#[inline(never)]
#[optimize(size)]
pub(crate) fn kit_crc(kit: Option<&Kit>) -> KitCrc {
    KitCrc(records_crc(&[], |w| {
        put_kit(w, kit)?;
        put_kit_sounds(w, kit)?;
        put_kit_variety(w, kit)
    }))
}

/// Every `Kit::DEFAULT` a project may hold untouched on each Part, so with
/// nothing to lose (chimera#107): each release's, today's last. When
/// `Kit::DEFAULT` moves, add its CRC; never drop or change one a release
/// shipped. 0.3.0 and before had no kits.
const SHIPPED_DEFAULTS: [KitCrc; 2] = [
    // 0.4.0: the TONE kit, TOM's NOISE 20 (`Kit::tone` has since moved to
    // 10, which no build had as its default).
    KitCrc(0x7D4E_D762),
    // 0.4.1: the NIMBLE line (ADR 0387).
    KitCrc(0x5227_7DEC),
];

/// A project Part's `KitVariety` record (`KitDoor::put_variety`).
#[inline(never)]
#[optimize(size)]
pub(super) fn put_variety(
    writer: &mut RecordWriter<'_>,
    kit: Option<&Kit>,
) -> Result<(), StoreError> {
    put_kit_variety(writer, kit)
}

/// A project Part's `KitVariety` record read (`KitDoor::read_variety`).
#[inline(never)]
#[optimize(size)]
pub(super) fn read_variety(
    read: &mut KitRead,
    payload: &[u8],
    kit: Option<&mut Kit>,
) -> Result<bool, FileError> {
    read.variety(payload, kit)
}

/// `kit` back to `Kit::DEFAULT`, in place.
#[optimize(size)]
fn reset(kit: &mut Kit) {
    for p in PadId::ALL {
        *kit.pad_mut(p) = Kit::default_pad(p);
    }
    kit.set_tonal(Tonal::Off);
    kit.set_variety(KitVariety::DEFAULT);
    kit.keep_variety(None);
}

/// `KitDoor::same_kit`: a DRUM Sound's entry holds its kit, any other
/// none (`put_entry_kit`).
#[inline(never)]
#[optimize(size)]
pub(super) fn same_kit(
    tail: Option<&[u8]>,
    sound: &crate::preset::Sound,
    kit: Option<&Kit>,
) -> bool {
    match (tail, kit.filter(|_| sound.engine() == EngineType::Drum)) {
        (Some(records), Some(drum_kit)) => tail_crc(records) == kit_crc(Some(drum_kit)),
        (tail, drum_kit) => tail.is_none() && drum_kit.is_none(),
    }
}

/// A slot's kit records' CRC, as `kit_crc` hashes a kit's.
#[optimize(size)]
fn tail_crc(records: &[u8]) -> KitCrc {
    KitCrc(records_crc(records, |_| Ok(())))
}

/// `KitDoor::weigh_save`. A Part with Part `saving`'s kit has nothing to
/// lose or land.
#[inline(never)]
#[optimize(size)]
pub(super) fn weigh_save(project: &Project, parts: PartSet, saving: PartId) -> SavedOver {
    let kit = project.kits.kit(saving);
    let holds_kit = project.part(saving).sound.engine() == EngineType::Drum;
    let mut over = SavedOver::NONE;
    for part in parts.iter().filter(|&part| project.kits.kit(part) != kit) {
        match seen(project, part) {
            KitSeen::InSlot(_) => over.moved = over.moved.with(part),
            KitSeen::Unsaved(_) if holds_kit => over.own = over.own.with(part),
            KitSeen::Unsaved(_) | KitSeen::Closed | KitSeen::Default(_) | KitSeen::InLibrary(_) => {
            }
        }
    }
    over
}

/// `KitDoor::kit_risk`.
#[inline(never)]
#[optimize(size)]
pub(super) fn kit_risk(project: &Project, src: PartSource) -> Option<KitRisk> {
    let PartFrom::Slot(slot) = src.from else {
        return None;
    };
    slot_kit(project, slot)?;
    if !seen(project, src.part).unsaved() {
        return None;
    }
    Some(match project.part(src.part).sound.engine() {
        EngineType::Drum => KitRisk::InPlay,
        EngineType::Algo
        | EngineType::Modal
        | EngineType::Tape
        | EngineType::Va
        | EngineType::Prism => KitRisk::OutOfPlay,
    })
}

/// `KitDoor::restart`.
#[inline(never)]
#[optimize(size)]
pub(super) fn restart(sc: &mut KitScan, kit: Option<&mut Kit>) {
    *sc = KitScan::NEW;
    if let Some(held) = kit {
        reset(held);
    }
}

/// A kit record belongs to a DRUM Sound's file only, after its `Engine`.
#[optimize(size)]
fn in_drum(scan: &KitScan) -> Result<(), FileError> {
    if scan.drum {
        Ok(())
    } else {
        Err(FileError::Corrupt)
    }
}

/// Every tag is named: a new one is weighed here before it compiles.
#[inline(never)]
#[optimize(size)]
pub(super) fn scan(
    scan: &mut KitScan,
    e: &Event<'_>,
    kit: Option<&mut Kit>,
) -> Result<(), FileError> {
    let (tag, p) = match *e {
        Event::Header(_) => {
            *scan = KitScan::NEW;
            if let Some(k) = kit {
                reset(k);
            }
            return Ok(());
        }
        // The Sound's check skips or refuses it.
        Event::Record(ReadTag::Unknown(_), _) => return Ok(()),
        Event::Record(ReadTag::Known(tag), p) => (tag, p),
    };
    match tag {
        RecordTag::Engine => {
            scan.drum = p == [EngineType::Drum.disk_code()];
            Ok(())
        }
        RecordTag::Kit => {
            in_drum(scan)?;
            scan.lossy |= scan.read.kit(p, kit)?;
            Ok(())
        }
        RecordTag::KitSound => {
            in_drum(scan)?;
            scan.lossy |= scan.read.sound(p, kit)?;
            Ok(())
        }
        RecordTag::KitVariety => {
            in_drum(scan)?;
            scan.lossy |= scan.read.variety(p, kit)?;
            Ok(())
        }
        // The Sound's, or a project's the Sound's check refuses.
        RecordTag::Block
        | RecordTag::Registry
        | RecordTag::ModDests
        | RecordTag::Routes
        | RecordTag::LastProject
        | RecordTag::Slot
        | RecordTag::Part
        | RecordTag::Fx
        | RecordTag::Origin
        | RecordTag::Tempo
        | RecordTag::OrbitBlock
        | RecordTag::OrbitNotes
        | RecordTag::OrbitChord
        | RecordTag::Orbit
        | RecordTag::OrbitScale
        | RecordTag::PoolSource
        | RecordTag::SourceRef
        | RecordTag::SourceHead
        | RecordTag::SourceData
        | RecordTag::SourceZones
        | RecordTag::ZoneTune
        | RecordTag::TapRoutes
        | RecordTag::Build
        | RecordTag::Note
        | RecordTag::MidiMap
        | RecordTag::Bindings
        | RecordTag::PerfRoutes
        | RecordTag::Controller
        | RecordTag::MapSection
        | RecordTag::MapRows
        | RecordTag::Scala => Ok(()),
    }
}

/// `KitSound`s with no `Kit` are a kit in part: `Corrupt`. A whole kit's
/// pads with none take `ready`'s Sound's.
#[inline(never)]
#[optimize(size)]
pub(super) fn found(scan: &KitScan, ready: Ready<'_>) -> Result<KitFound, FileError> {
    let r: &KitRead = &scan.read;
    let kit = match (r.has_kit(), r.pads() == PadSet::EMPTY) {
        (true, _) => {
            if let Some((kit, sound)) = ready {
                fill_pad_sounds(kit, r.pads(), sound);
            }
            FileKit::Whole(r.pads())
        }
        (false, true) => FileKit::Absent,
        (false, false) => return Err(FileError::Corrupt),
    };
    Ok(KitFound {
        kit,
        lossy: scan.lossy,
    })
}

/// `KitDoor::kit_end`.
#[inline(never)]
#[optimize(size)]
pub(super) fn kit_end(scan: &KitScan, ready: Ready<'_>) -> Result<KitEnd, FileError> {
    let read = found(scan, ready)?;
    Ok(KitEnd {
        cost: matches!(read.kit, FileKit::Whole(_)).then_some(KitBytes::WHOLE),
        lossy: read.lossy,
    })
}

/// After Part `id`'s Sound loaded from the library: a DRUM Sound brings
/// its file's kit (the scratch, its missing pad sounds from the Sound,
/// ADR 0269), which the library holds, or the default kit if its file
/// has none. Another engine's leaves the Part's kit: its file can hold
/// none (`scan` refuses one).
#[inline(never)]
#[optimize(size)]
pub(super) fn land(p: &mut Project, id: PartId, found: KitFound) {
    match (p.part(id).sound.engine(), found.kit) {
        (EngineType::Drum, FileKit::Whole(own)) => {
            p.kits.land(id);
            let i = id.index();
            fill_pad_sounds(p.kits.kit_mut(id), own, &p.perf.parts[i].sound.params);
            let crc = kit_crc(Some(p.kits.kit(id)));
            p.kits.set_mark(id, KitMark::held(crc));
        }
        (EngineType::Drum, FileKit::Absent) => reset(p.kits.kit_mut(id)),
        (
            EngineType::Algo
            | EngineType::Modal
            | EngineType::Tape
            | EngineType::Va
            | EngineType::Prism,
            FileKit::Absent | FileKit::Whole(_),
        ) => {}
    }
}

/// Slot `slot`'s kit records: the entry's last.
#[optimize(size)]
fn slot_kit(project: &Project, slot: SlotId) -> Option<&[u8]> {
    project.pool.get(slot)?.split_kit().1
}

/// Each record of `tail` through `scan`, onto `kit` if given.
#[optimize(size)]
fn scan_tail(tail: &[u8], kit: Option<&mut Kit>) -> Result<KitFound, FileError> {
    let mut sc = KitScan::NEW;
    sc.drum = true;
    let mut kit = kit;
    let mut left = tail;
    while let [t0, t1, l0, l1, rest @ ..] = left {
        let len = usize::from(u16::from_le_bytes([*l0, *l1]));
        let (Some(tag), Some((body, next))) = (
            RecordTag::from_code(u16::from_le_bytes([*t0, *t1])),
            rest.split_at_checked(len),
        ) else {
            return Err(FileError::Corrupt);
        };
        scan(
            &mut sc,
            &Event::Record(ReadTag::Known(tag), body),
            kit.as_deref_mut(),
        )?;
        left = next;
    }
    found(&sc, None)
}

/// After Part `id`'s Sound loaded from `slot` (ADR 0391): a DRUM
/// entry's kit, read once onto the scratch, lands if whole; none, or
/// one in part, leaves the Part's.
#[inline(never)]
#[optimize(size)]
pub(super) fn land_slot(project: &mut Project, id: PartId, slot: SlotId, how: KitLanding) {
    if how == KitLanding::Keep || project.part(id).sound.engine() != EngineType::Drum {
        return;
    }
    let Project {
        pool, kits, perf, ..
    } = project;
    // The scratch kit is a library read's too: its adopt now refuses.
    pool.touch_scratch();
    let Some(tail) = pool.get(slot).and_then(|entry| entry.split_kit().1) else {
        return;
    };
    let scratch = kits.scratch_mut();
    reset(scratch);
    let Ok(KitFound {
        kit: FileKit::Whole(own),
        ..
    }) = scan_tail(tail, Some(scratch))
    else {
        return;
    };
    kits.land(id);
    fill_pad_sounds(kits.kit_mut(id), own, &perf.part(id).sound.params);
}

#[inline(never)]
#[optimize(size)]
pub(super) fn seen(p: &Project, id: PartId) -> KitSeen {
    let crc = kit_crc(Some(p.kits.kit(id)));
    let in_slot = match p.part(id).origin {
        Origin::Slot { slot, .. } => slot_kit(p, slot).is_some_and(|tail| tail_crc(tail) == crc),
        Origin::Init(_) => false,
    };
    if SHIPPED_DEFAULTS.contains(&crc) {
        KitSeen::Default(crc)
    } else if in_slot {
        KitSeen::InSlot(crc)
    } else if p.kits.mark(id) == KitMark::held(crc) {
        KitSeen::InLibrary(crc)
    } else {
        KitSeen::Unsaved(crc)
    }
}

#[cfg(test)]
mod tests {
    use crate::dsp::drum::types::{Kit, KitVariety, PadId, Variety};
    use crate::midi_map::KeptMap;
    use crate::params::EngineType;
    use crate::preset::Sound;
    use chimera_midi::value::U7;

    use super::super::super::pool::entry_len;
    use super::{KitBytes, SHIPPED_DEFAULTS, kit_crc};

    /// `Kit::DEFAULT` moved: add its CRC, keep the old one (its projects
    /// are out there; `kit_library_test`'s `shipped` loads each).
    #[test]
    fn todays_default_is_the_last_shipped() {
        assert_eq!(SHIPPED_DEFAULTS.last(), Some(&kit_crc(None)));
    }

    /// A kit that varies writes every record: `KitBytes::WHOLE` to the byte.
    #[test]
    fn a_whole_kit_costs_whole_kit_bytes() {
        crate::bank2::DOOR_CELL.open_host_if_linked();
        let mut kit = Kit::DEFAULT;
        kit.set_variety(KitVariety::clamped(50));
        kit.pad_mut(PadId::ALL[0])
            .set_variety(Variety::new(U7::MAX));
        let drum = Sound::init(EngineType::Drum);
        let with = entry_len(&drum, &KeptMap::EMPTY, Some(&kit));
        let without = entry_len(&drum, &KeptMap::EMPTY, None);
        assert_eq!(with - without, KitBytes::WHOLE.get());
    }
}
