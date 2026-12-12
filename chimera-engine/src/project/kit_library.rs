// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A DRUM Part's kit beside its Sound (ADR 0305): in the library's file,
//! and what a library load would lose of it. Bank 1's side: the types
//! and the door to `kern`, which is bank 2's.

mod kern;

pub(crate) use kern::kit_crc;

use chimera_hal::store::StoreError;

use crate::dsp::drum::types::{Kit, KitVarietyBytes, PadSet};
use crate::storage::{Event, FileError, ReadTag, RecordTag, RecordWriter};

use super::codec::KitRead;
use super::{PartId, PartSet, Project, SlotId};

/// A kit's CRC: its records', so two kits a card round trip can't tell
/// apart are one. Its own type: never a Sound's CRC. Only `kern` makes
/// one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KitCrc(u32);

/// The kit the library holds for a Part: the one its last library load
/// brought or its last library save wrote, if any. Never stored, and no
/// project load sets it: a project's file is no second copy, as the next
/// save writes over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KitMark(Option<KitCrc>);

impl KitMark {
    /// No library file known to hold the Part's kit.
    pub const NONE: KitMark = KitMark(None);

    #[inline(always)]
    pub(super) fn held(crc: KitCrc) -> KitMark {
        KitMark(Some(crc))
    }
}

/// A Part's kit as a library load's guard reads it, whatever engine the
/// Part plays: where it is kept, and its CRC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitSeen {
    /// Bank 2 closed: unread, and no load lands a kit.
    Closed,
    /// `Kit::DEFAULT`, or an earlier release's (chimera#107): nothing to
    /// lose.
    Default(KitCrc),
    /// The kit its mark says the library holds.
    InLibrary(KitCrc),
    /// The kit its Part's slot holds (ADR 0391).
    InSlot(KitCrc),
    /// Neither: a library load of a DRUM Sound would lose it.
    Unsaved(KitCrc),
}

impl KitSeen {
    #[inline(always)]
    pub fn unsaved(self) -> bool {
        matches!(self, KitSeen::Unsaved(_))
    }

    /// For a witness: which, then the CRC. Never all zero.
    #[optimize(size)]
    pub(super) fn bytes(self) -> [u8; 5] {
        let (tag, crc) = match self {
            KitSeen::Closed => (1, 0),
            KitSeen::Default(c) => (2, c.0),
            KitSeen::InLibrary(c) => (3, c.0),
            KitSeen::Unsaved(c) => (4, c.0),
            KitSeen::InSlot(slot_crc) => (5, slot_crc.0),
        };
        let [a, b, c, d] = crc.to_le_bytes();
        [tag, a, b, c, d]
    }
}

/// A DRUM Part's kit against the library, for the Part's status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitState {
    /// The default kit, one the library holds, or a kit out of play (the
    /// Part plays another engine, or bank 2 is closed).
    Kept,
    /// In play and in no library file.
    Edited,
}

/// What a library file's records say of a kit, as they come (both
/// passes): the file's engine, the shared `KitRead`, and whether a save
/// would write other bytes. Only `kern` reads or writes it.
#[derive(Clone, Copy, Debug)]
pub struct KitScan {
    drum: bool,
    read: KitRead,
    lossy: bool,
}

impl KitScan {
    pub(super) const NEW: KitScan = KitScan {
        drum: false,
        read: KitRead::NONE,
        lossy: false,
    };
}

/// The kit a library file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKit {
    /// No kit record: a Sound's own save, another engine's, or a file
    /// from before ADR 0305.
    Absent,
    /// A `Kit`, and these pads' own `KitSound`s; the others take the
    /// Sound's (ADR 0269).
    Whole(PadSet),
}

/// A library file's kit, read: what `adopt` lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KitFound {
    kit: FileKit,
    /// A kit record held a value this firmware reads as another.
    lossy: bool,
}

impl KitFound {
    #[inline(always)]
    pub fn kit(self) -> FileKit {
        self.kit
    }

    #[inline(always)]
    pub fn lossy(self) -> bool {
        self.lossy
    }
}

/// A library read's kit, with the door's state: a closed door is a value
/// its caller handles, not a silent nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadKit {
    /// Bank 2 closed: kit records unread, no kit lands.
    Closed,
    Found(KitFound),
}

/// A whole kit's records' bytes in a pool entry, at most: what a
/// project's slot kit costs the load's plan (ADR 0391).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KitBytes(usize);

impl KitBytes {
    const WHOLE: KitBytes = KitBytes(super::codec::WHOLE_KIT_BYTES);

    #[inline(always)]
    pub fn get(self) -> usize {
        self.0
    }
}

/// A kit to fill as its records end, and the Sound whose FILTER and AMP
/// its pads with no `KitSound` take (ADR 0269).
pub(super) type Ready<'a> = Option<(&'a mut Kit, &'a crate::params::ParamSnapshot)>;

/// A kit's records at their end (`KitDoor::kit_end`): what a whole kit
/// costs the plan, none if absent, and whether a value read as another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KitEnd {
    pub cost: Option<KitBytes>,
    pub lossy: bool,
}

/// `KitDoor::kit_end`'s entry.
type KitEndFn = fn(&KitScan, Ready<'_>) -> Result<KitEnd, FileError>;

/// What a slot load does with a DRUM entry's kit (ADR 0391).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitLanding {
    /// Over a kit with nothing to lose, or one the guard asked about: the
    /// slot's kit lands.
    Land,
    /// A library load (its file's kit lands after, `land`), or a program
    /// change over an unsaved kit: the Part's stays.
    Keep,
}

/// The other Parts on a slot a Part saves over, by their kits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SavedOver {
    /// Their kit was the slot's and is no longer: UPDATE lands the new one.
    pub moved: PartSet,
    /// Their kit is their own edit, which the slot's new one would replace:
    /// no UPDATE is offered (ADR 0402).
    pub own: PartSet,
}

impl SavedOver {
    const NONE: SavedOver = SavedOver {
        moved: PartSet::EMPTY,
        own: PartSet::EMPTY,
    };
}

/// A Part's unsaved kit a slot's load would lose, by the question that
/// asks about it (ADR 0402).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitRisk {
    /// A DRUM Part's: SAVE PART FIRST keeps it.
    InPlay,
    /// Kept on a Part of another engine, whose slot can't hold it: KIT NOT
    /// IN LIBRARY.
    OutOfPlay,
}

/// What a library save did with the Part's kit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitPut {
    /// A DRUM Part's kit, in the file at this CRC.
    Written(KitCrc),
    /// Not a DRUM Part's Sound: no kit belongs in its file.
    NotDrum,
    /// A DRUM Part's, and bank 2 is closed: nothing written.
    Closed,
}

/// `KitDoor`'s mark: a table at the slot that isn't this one fails the
/// boot's door check (`kit_door_ok`).
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
struct Magic(u32);

const MAGIC: Magic = Magic(0xB2E0_0305);

/// What bank 1 may call of a kit's library records and marks (ADR 0305),
/// all bank 2's with `bank2` (`kern`), at its own slot in the S4 groups
/// (`KIT_DOOR_ADDR`, `bank2.x`): the door's own table is full.
#[repr(C)]
pub struct KitDoor {
    magic: Magic,
    put: fn(&Kit, &mut RecordWriter<'_>) -> Result<KitCrc, StoreError>,
    scan: fn(&mut KitScan, &Event<'_>, Option<&mut Kit>) -> Result<(), FileError>,
    found: fn(&KitScan, Ready<'_>) -> Result<KitFound, FileError>,
    land: fn(&mut Project, PartId, KitFound),
    seen: fn(&Project, PartId) -> KitSeen,
    put_variety: fn(&mut RecordWriter<'_>, Option<&Kit>) -> Result<(), StoreError>,
    read_variety: ReadVariety,
    land_slot: fn(&mut Project, PartId, SlotId, KitLanding),
    restart: fn(&mut KitScan, Option<&mut Kit>),
    kit_risk: fn(&Project, super::PartSource) -> Option<KitRisk>,
    kit_end: KitEndFn,
    weigh_save: fn(&Project, PartSet, PartId) -> SavedOver,
    same_kit: fn(Option<&[u8]>, &crate::preset::Sound, Option<&Kit>) -> bool,
}

/// `KitDoor::read_variety`'s entry.
type ReadVariety =
    fn(&mut super::codec::KitRead, &[u8], Option<&mut Kit>) -> Result<bool, FileError>;

#[cfg(feature = "bank2")]
// SAFETY: `bank2.x` links `KIT_DOOR`, a `KitDoor`, at `KIT_DOOR_ADDR` in
// every firmware build with `bank2` (its assert, `__bank2_kit_door`).
const SLOT: crate::bank2::DoorSlot<KitDoor> =
    unsafe { crate::bank2::DoorSlot::new(crate::bank2::KIT_DOOR_ADDR) };

#[cfg(feature = "bank2")]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2.door.kit"))]
#[used]
static KIT_DOOR: KitDoor = KitDoor::OWN;

/// The kit's table in judged door `j` answers (the boot's door check,
/// run before the door opens).
#[cfg(feature = "bank2")]
pub fn kit_door_ok(j: &crate::bank2::Judged) -> bool {
    j.with_slot(SLOT, |d| d.magic == MAGIC)
}

impl KitDoor {
    const OWN: KitDoor = KitDoor {
        magic: MAGIC,
        put: kern::put,
        scan: kern::scan,
        found: kern::found,
        land: kern::land,
        seen: kern::seen,
        put_variety: kern::put_variety,
        read_variety: kern::read_variety,
        land_slot: kern::land_slot,
        restart: kern::restart,
        kit_risk: kern::kit_risk,
        kit_end: kern::kit_end,
        same_kit: kern::same_kit,
        weigh_save: kern::weigh_save,
    };

    /// `f` on the kit's table: bank 2's through the door on the unit,
    /// `None` closed; this build's own elsewhere. A host test under
    /// `bank2` answers as the unit does: only while the door cell is
    /// open.
    #[inline(always)]
    #[optimize(size)]
    fn with<R>(f: impl FnOnce(&KitDoor) -> R) -> Option<R> {
        #[cfg(all(feature = "bank2", target_os = "none"))]
        {
            crate::bank2::DOOR_CELL.with_slot(SLOT, f)
        }
        #[cfg(not(all(feature = "bank2", target_os = "none")))]
        {
            #[cfg(feature = "bank2")]
            if !crate::bank2::DOOR_CELL.is_open() {
                return None;
            }
            Some(f(&KitDoor::OWN))
        }
    }

    /// A project Part's `KitVariety` record (ADR 0372), bank 2's: closed,
    /// the one the kit kept unread, as read.
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn put_variety(
        writer: &mut RecordWriter<'_>,
        kit: Option<&Kit>,
    ) -> Result<(), StoreError> {
        let opened = Self::with(|door| (door.put_variety)(&mut *writer, kit));
        opened.unwrap_or_else(|| match kit.and_then(Kit::kept_variety) {
            Some(raw) => writer.put(RecordTag::KitVariety, raw),
            None => Ok(()),
        })
    }

    /// A project Part's `KitVariety` record onto `kit` if given (ADR
    /// 0372), bank 2's; whether a save would write other bytes. Closed,
    /// kept unread on `kit` (which plays as set) for `put_variety` to
    /// write back. A closed read checks the length alone (`Bounds`): a
    /// record before its `Kit`, or a second, which open is `Corrupt`, is
    /// kept; this firmware's writer makes neither.
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn read_variety(
        read: &mut super::codec::KitRead,
        payload: &[u8],
        kit: Option<&mut Kit>,
    ) -> Result<bool, FileError> {
        let mut kit = kit;
        let opened = Self::with(|door| (door.read_variety)(read, payload, kit.as_deref_mut()));
        opened.unwrap_or_else(|| {
            let raw = KitVarietyBytes::try_from(payload).map_err(|_| FileError::Bounds)?;
            if let Some(kit) = kit {
                kit.keep_variety(Some(raw));
            }
            Ok(false)
        })
    }

    /// `kit`'s records after a DRUM library Sound's: a `Kit`, then a
    /// `KitSound` a pad, as a project's Part writes them. `None` closed.
    #[inline(always)]
    #[optimize(size)]
    pub(super) fn put(kit: &Kit, w: &mut RecordWriter<'_>) -> Result<Option<KitCrc>, StoreError> {
        Self::with(|d| (d.put)(kit, w)).transpose()
    }

    /// One event of a library Part's file, either pass: the header
    /// starts `scan` anew (and resets `kit`, pass 2's scratch); a `Kit` or
    /// `KitSound` record is checked, and lands on `kit` if given. Whether
    /// the event was a kit record: the kit's alone, which the Sound's own
    /// check would refuse. Closed, it is still the kit's, unread, and
    /// the scan lossy. Out of line: every reader shares the one call.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn scan(
        scan: &mut KitScan,
        e: &Event<'_>,
        kit: Option<&mut Kit>,
    ) -> Result<bool, FileError> {
        let mine = matches!(e, Event::Record(ReadTag::Known(tag), _) if tag.is_kit());
        match Self::with(|door| (door.scan)(scan, e, kit)) {
            Some(read) => read?,
            // Closed, a kit record is passed over: lossy (ADR 0391).
            None => scan.lossy |= mine,
        }
        Ok(mine)
    }

    /// The file's kit at a pass's end, onto `ready` if whole; a kit in
    /// part is `Corrupt`.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn found(scan: &KitScan, ready: Ready<'_>) -> Result<ReadKit, FileError> {
        match Self::with(|door| (door.found)(scan, ready)) {
            Some(r) => r.map(ReadKit::Found),
            None => Ok(ReadKit::Closed),
        }
    }

    /// The kit a library read found, onto Part `id` after its Sound's
    /// load.
    #[inline(always)]
    #[optimize(size)]
    pub(super) fn land(p: &mut Project, id: PartId, found: KitFound) {
        Self::with(|d| (d.land)(p, id, found));
    }

    /// Slot `slot`'s kit onto Part `id` after its Sound's load (ADR 0391).
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn land_slot(project: &mut Project, id: PartId, slot: SlotId, how: KitLanding) {
        Self::with(|door| (door.land_slot)(project, id, slot, how));
    }

    /// A project `Slot`'s kit begins: `scan` anew, `kit` the default.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn restart(scan: &mut KitScan, kit: Option<&mut Kit>) {
        Self::with(|door| (door.restart)(scan, kit));
    }

    /// A kit's records at their end, a project `Slot`'s or a library
    /// file's, either pass: a kit in part is `Corrupt`, one read as
    /// another lossy (ADR 0312). A whole kit fills `ready`'s missing pad
    /// sounds from its Sound's (ADR 0269) and costs `KitBytes`; none, or
    /// closed, nothing.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn kit_end(scan: &KitScan, ready: Ready<'_>) -> Result<KitEnd, FileError> {
        Self::with(|door| (door.kit_end)(scan, ready)).unwrap_or(Ok(KitEnd {
            cost: None,
            lossy: scan.lossy,
        }))
    }

    /// A slot's kit records `tail` are the ones `sound` and `kit` would
    /// store (ADR 0391). Closed, none is stored: only no kit is the same.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn same_kit(
        tail: Option<&[u8]>,
        sound: &crate::preset::Sound,
        kit: Option<&Kit>,
    ) -> bool {
        Self::with(|door| (door.same_kit)(tail, sound, kit)).unwrap_or(tail.is_none())
    }

    /// Part `saving` is to save over the slot `parts` play: whose kit that
    /// moves, and whose it must not. Before the store: after it, a kit the
    /// save moved reads `Unsaved` too.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn weigh_save(project: &Project, parts: PartSet, saving: PartId) -> SavedOver {
        Self::with(|door| (door.weigh_save)(project, parts, saving)).unwrap_or(SavedOver::NONE)
    }

    /// The unsaved kit `src`'s load would land a kit over, if any.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn kit_risk(project: &Project, src: super::PartSource) -> Option<KitRisk> {
        Self::with(|door| (door.kit_risk)(project, src)).flatten()
    }

    /// Part `id`'s kit against the library.
    #[inline(always)]
    #[optimize(size)]
    pub(super) fn seen(p: &Project, id: PartId) -> KitSeen {
        Self::with(|d| (d.seen)(p, id)).unwrap_or(KitSeen::Closed)
    }
}
