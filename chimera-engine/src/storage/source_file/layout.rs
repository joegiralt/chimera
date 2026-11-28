// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::store::{Dir, FileName};
use chimera_hal::units::Bytes;

use super::super::{SourceRef, Stem};
use crate::dsp::tape_engine::read::{
    DESC_LEN, Descriptor, MAX_ZONES, MIN_SOURCE_FRAMES, Shape, ZONE_LAYOUT_LEN,
};
use crate::name::SoundName;

use super::super::Crc32;
use super::super::frame::{HEADER_LEN, RECORD_HEAD_LEN, TRAILER_LEN};
use super::super::record::RecordBuf;
use super::{
    MAX_ZONE_COUNT, SOURCE_DATA_MAX, SOURCE_HEAD_LEN, SourceLayout, SourceZones, ZONE_LEN,
};

/// A source file's head (ADR 0093): `SourceRef` 10, `shape` 1, `count` 1,
/// `root` 2 (MIDI cents), `period` 4 (Q16.16; 0 is unpitched), name 16.
/// Root, period and name are labels: the CRC never covers them. Root and
/// period are the import's estimate, copied into the Sound's
/// `TapeEngineParams` (ROOT, PERIOD) when SOURCE picks the file; the voice
/// tunes from the Sound, never from here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceHead {
    pub sref: SourceRef,
    pub shape: Shape,
    pub count: u8,
    pub root: u16,
    pub period_q16: u32,
    pub name: SoundName,
}

impl SourceHead {
    #[optimize(size)]
    pub fn to_bytes(&self) -> [u8; SOURCE_HEAD_LEN] {
        let mut b = [0; SOURCE_HEAD_LEN];
        b[..10].copy_from_slice(&self.sref.to_bytes());
        (b[10], b[11]) = (self.shape as u8, self.count);
        b[12..14].copy_from_slice(&self.root.to_le_bytes());
        b[14..18].copy_from_slice(&self.period_q16.to_le_bytes());
        b[18..].copy_from_slice(&self.name.padded());
        b
    }

    /// `None` unless exactly 34 bytes with a known shape and a valid name.
    #[optimize(size)]
    pub fn from_bytes(b: &[u8]) -> Option<SourceHead> {
        let b: &[u8; SOURCE_HEAD_LEN] = b.try_into().ok()?;
        let (sref, rest) = b.split_at(10);
        let (labels, name) = rest.split_at(8);
        Some(SourceHead {
            sref: SourceRef::from_bytes(sref)?,
            shape: Shape::from_code(labels[0])?,
            count: labels[1],
            root: u16::from_le_bytes([labels[2], labels[3]]),
            period_q16: u32::from_le_bytes([labels[4], labels[5], labels[6], labels[7]]),
            name: SoundName::from_padded(name.try_into().ok()?).ok()?,
        })
    }
}

/// One zone of a `ZoneSet` (spec § 8): its frames in the source, the
/// MIDI note it serves, and its labels. 15 B on disk. Its layout
/// (`start`, `frames`, `key`) is in the CRC and in `held`; `root` and
/// `period` are labels, as a head's are, copied into the Sound's
/// `ZoneTune` when SOURCE picks the set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Zone {
    pub start: u32,
    pub frames: u32,
    pub key: u8,
    pub root: u16,
    pub period_q16: u32,
}

impl Zone {
    /// What `held` and the CRC carry of it: `start`, `frames`, `key`.
    #[optimize(size)]
    fn layout(&self) -> [u8; ZONE_LAYOUT_LEN] {
        let mut b = [0; ZONE_LAYOUT_LEN];
        b[..4].copy_from_slice(&self.start.to_le_bytes());
        b[4..8].copy_from_slice(&self.frames.to_le_bytes());
        b[8] = self.key;
        b
    }

    #[optimize(size)]
    fn to_bytes(self) -> [u8; ZONE_LEN] {
        let mut b = [0; ZONE_LEN];
        b[..ZONE_LAYOUT_LEN].copy_from_slice(&self.layout());
        b[9..11].copy_from_slice(&self.root.to_le_bytes());
        b[11..].copy_from_slice(&self.period_q16.to_le_bytes());
        b
    }

    #[optimize(size)]
    fn from_bytes(b: &[u8; ZONE_LEN]) -> Zone {
        let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        Zone {
            start: u32_at(0),
            frames: u32_at(4),
            key: b[8],
            root: u16::from_le_bytes([b[9], b[10]]),
            period_q16: u32_at(11),
        }
    }
}

impl SourceZones {
    #[optimize(size)]
    pub fn new(zones: &[Zone]) -> Option<SourceZones> {
        let n = u8::try_from(zones.len()).ok()?;
        if !(1..=MAX_ZONES).contains(&n) {
            return None;
        }
        let (mut at, mut key) = (0u32, None::<u8>);
        for z in zones {
            let fits = z.start == at
                && z.frames >= MIN_SOURCE_FRAMES
                && z.key <= 127
                && key.is_none_or(|k| z.key > k);
            if !fits {
                return None;
            }
            at = z.start.checked_add(z.frames)?;
            key = Some(z.key);
        }
        let mut all = [Zone::default(); MAX_ZONE_COUNT];
        all[..zones.len()].copy_from_slice(zones);
        Some(SourceZones { zones: all, n })
    }

    #[optimize(size)]
    pub fn zones(&self) -> &[Zone] {
        &self.zones[..self.n as usize]
    }

    /// The frames the zones cover, end to end: their source's.
    #[optimize(size)]
    pub fn frames(&self) -> u32 {
        let last = self.zones()[self.zones().len() - 1];
        last.start + last.frames
    }

    /// The record's payload: `ZONE_LEN` bytes a zone.
    #[optimize(size)]
    pub fn to_record(&self) -> RecordBuf {
        let mut r = RecordBuf::new();
        self.zones().iter().for_each(|z| r.bytes(&z.to_bytes()));
        r
    }

    /// `None` unless whole zones that `new` takes.
    #[optimize(size)]
    pub fn from_record(p: &[u8]) -> Option<SourceZones> {
        let (zones, rest) = p.as_chunks::<ZONE_LEN>();
        if !rest.is_empty() || zones.len() > MAX_ZONE_COUNT {
            return None;
        }
        let mut all = [Zone::default(); MAX_ZONE_COUNT];
        for (z, b) in all.iter_mut().zip(zones) {
            *z = Zone::from_bytes(b);
        }
        SourceZones::new(&all[..zones.len()])
    }
}

impl SourceLayout {
    /// A `Plain` or `Transwave` head: it has no layout.
    // Not size-optimised: its frame grows on the stack check's deepest chain (ADR 0267).
    pub fn whole(head: SourceHead) -> Option<SourceLayout> {
        let l = SourceLayout { head, zones: None };
        (head.shape != Shape::ZoneSet && l.playable()).then_some(l)
    }

    /// A `ZoneSet` head with its zones: `count` of them, ending at its
    /// frames.
    #[optimize(size)]
    pub fn zoned(head: SourceHead, zones: SourceZones) -> Option<SourceLayout> {
        let l = SourceLayout {
            head,
            zones: Some(zones),
        };
        let fits = head.shape == Shape::ZoneSet
            && head.count == zones.n
            && head.sref.frames == zones.frames();
        (fits && l.playable()).then_some(l)
    }

    #[optimize(size)]
    fn playable(&self) -> bool {
        self.head.sref.frames >= MIN_SOURCE_FRAMES
            && self.descriptor().is_some()
            && held_len(self.head.sref)
                .and_then(|n| n.checked_add(self.layout_len()))
                .is_some()
    }

    #[optimize(size)]
    pub fn head(&self) -> &SourceHead {
        &self.head
    }

    /// A `ZoneSet`'s zones; none for a whole source.
    #[optimize(size)]
    pub fn zones(&self) -> &[Zone] {
        self.zones.as_ref().map_or(&[], SourceZones::zones)
    }

    /// The descriptor `held` starts with: the whole source, no head.
    #[optimize(size)]
    fn descriptor(&self) -> Option<Descriptor> {
        Descriptor::whole(self.head.shape, self.head.count, self.head.sref.rate)
    }

    #[optimize(size)]
    fn layout_len(&self) -> usize {
        ZONE_LAYOUT_LEN * self.zones().len()
    }

    /// Where the samples start in `held`: after the descriptor and layout.
    #[optimize(size)]
    pub fn data_start(&self) -> usize {
        DESC_LEN + self.layout_len()
    }

    /// The packed samples' bytes: two frames in three.
    #[optimize(size)]
    pub fn data_len(&self) -> usize {
        3 * self.head.sref.frames.div_ceil(2) as usize
    }

    /// The bytes the arena holds for the source whole (spec § 1, § 8): the
    /// descriptor, a `ZoneSet`'s layout, then the samples.
    #[optimize(size)]
    pub fn held_len(&self) -> usize {
        self.data_start() + self.data_len()
    }

    /// The CRC its samples `packed` must hash to: its stem.
    #[optimize(size)]
    pub fn crc(&self, packed: &[u8]) -> u32 {
        let mut c = self.crc_prefix();
        c.update(packed);
        c.finish()
    }

    /// What the CRC covers before the samples: `shape`, `count`, then a
    /// `ZoneSet`'s layout.
    #[optimize(size)]
    pub(super) fn crc_prefix(&self) -> Crc32 {
        crc_prefix(self.head.shape, self.head.count, self.zones())
    }
}

/// The first `SourceData` record's offset in the file: after the header,
/// the head record and a zoned source's `SourceZones` record.
#[optimize(size)]
pub fn data_offset(l: &SourceLayout) -> Bytes {
    let zones = match l.zones().len() {
        0 => 0,
        n => RECORD_HEAD_LEN + ZONE_LEN * n,
    };
    Bytes::new((HEADER_LEN + RECORD_HEAD_LEN + SOURCE_HEAD_LEN + zones) as u32)
}

#[optimize(size)]
fn crc_prefix(shape: Shape, count: u8, zones: &[Zone]) -> Crc32 {
    let mut c = Crc32::new();
    c.update(&[shape as u8, count]);
    zones.iter().for_each(|z| c.update(&z.layout()));
    c
}

/// A shape held whole, with no zone layout: the shapes `source_crc`
/// hashes. A `ZoneSet` hashes its layout too, through `zone_set_crc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WholeShape {
    Plain,
    Transwave,
}

impl From<WholeShape> for Shape {
    #[optimize(size)]
    fn from(w: WholeShape) -> Shape {
        match w {
            WholeShape::Plain => Shape::Plain,
            WholeShape::Transwave => Shape::Transwave,
        }
    }
}

/// The source's CRC, its file's stem: over `shape`, `count` and the
/// packed bytes, never the labels. A `ZoneSet`'s is `zone_set_crc`, so a
/// `Plain` or `Transwave` CRC never changes.
#[optimize(size)]
pub fn source_crc(shape: WholeShape, count: u8, packed: &[u8]) -> u32 {
    let mut c = crc_prefix(shape.into(), count, &[]);
    c.update(packed);
    c.finish()
}

/// A `ZoneSet`'s CRC: `source_crc`'s, with each zone's `start`, `frames`
/// and `key` folded in after `count`. Never a zone's `root` or `period`:
/// a voice's reads and its zone choice depend on the layout, not on them.
#[optimize(size)]
pub fn zone_set_crc(zones: &SourceZones, packed: &[u8]) -> u32 {
    let mut c = crc_prefix(Shape::ZoneSet, zones.n, zones.zones());
    c.update(packed);
    c.finish()
}

/// The bytes the arena holds for a `Plain` or `Transwave` `r` whole: the
/// descriptor, then two frames in three bytes. A `ZoneSet` holds its
/// layout too (`held_len_zoned`). `None` past `usize`.
#[optimize(size)]
pub fn held_len(r: SourceRef) -> Option<usize> {
    let pairs = usize::try_from(r.frames.div_ceil(2)).ok()?;
    pairs.checked_mul(3)?.checked_add(DESC_LEN)
}

/// `held`'s start for `l`: the descriptor, then a `ZoneSet`'s layout, a
/// zone's `start`, `frames` and `key` each (spec § 8). Returns its length,
/// where the samples start. Panics if `out` is shorter.
#[optimize(size)]
pub fn write_descriptor(l: &SourceLayout, out: &mut [u8]) -> usize {
    // `playable` made `Descriptor::whole` of these three accept them: held
    // whole, no heads, no reach, so the rest is zero.
    let h = l.head();
    debug_assert!(l.descriptor().is_some());
    let d = &mut out[..DESC_LEN];
    d.fill(0);
    (d[0], d[1]) = (h.shape as u8, h.count);
    d[2..4].copy_from_slice(&h.sref.rate.to_le_bytes());
    for (i, z) in l.zones().iter().enumerate() {
        out[DESC_LEN + i * ZONE_LAYOUT_LEN..][..ZONE_LAYOUT_LEN].copy_from_slice(&z.layout());
    }
    l.data_start()
}

/// The fewest bytes a whole file of `r` takes, its samples in full
/// `SourceData` records: a listing shorter than this is a torn file.
#[optimize(size)]
pub fn source_file_min_len(r: SourceRef) -> Option<u32> {
    let data = held_len(r)? - DESC_LEN;
    let records = (1 + data.div_ceil(SOURCE_DATA_MAX)) * RECORD_HEAD_LEN;
    let n = HEADER_LEN + records + SOURCE_HEAD_LEN + data + TRAILER_LEN;
    u32::try_from(n).ok()
}

/// A source's `held`, from its file's length as `write_source` frames it
/// (`source_file_min_len`), with no read: exact for a `Plain` or
/// `Transwave` file, an upper bound for any file (a `ZoneSet`'s length can
/// parse as a whole file's, and then overcounts by up to 6 B a zone and 4).
/// `None` for a length no whole file has. A card row takes the shape from
/// the head, not from `Some` (Task 17).
#[optimize(size)]
pub fn held_for_file_len(len: u32) -> Option<u32> {
    let fixed = HEADER_LEN + RECORD_HEAD_LEN + SOURCE_HEAD_LEN + TRAILER_LEN;
    // The samples and their records' heads, one a `SOURCE_DATA_MAX`.
    let body = (len as usize).checked_sub(fixed)?;
    let records = body.div_ceil(SOURCE_DATA_MAX + RECORD_HEAD_LEN);
    let data = body.checked_sub(records * RECORD_HEAD_LEN)?;
    let framed = data > 0 && data % 3 == 0 && data.div_ceil(SOURCE_DATA_MAX) == records;
    framed
        .then(|| u32::try_from(DESC_LEN + data).ok())
        .flatten()
}

/// The zones a listed file of `r` holds, from its size: 0 for a whole
/// source as written, `n` for a `ZoneSet`, whose `SourceZones` record adds
/// `RECORD_HEAD_LEN + ZONE_LEN·n` B; at most `MAX_ZONES`, so a padded file
/// counts high, never low. `None` for a file shorter than a whole one: torn.
#[optimize(size)]
pub fn listed_zones(r: SourceRef, size: u32) -> Option<u8> {
    let extra = size.checked_sub(source_file_min_len(r)?)? as usize;
    // The record's head is less than a zone: it drops out of the division.
    const _: () = assert!(RECORD_HEAD_LEN < ZONE_LEN);
    Some((extra / ZONE_LEN).min(MAX_ZONE_COUNT) as u8)
}

/// What `held` takes for `r` with `zones` zones: `held_len`, then 9 B a
/// zone's layout. `None` past `usize`.
#[optimize(size)]
pub fn held_len_zoned(r: SourceRef, zones: u8) -> Option<usize> {
    held_len(r)?.checked_add(ZONE_LAYOUT_LEN * zones as usize)
}

/// `/CHIMERA/TAPES/<CRC>.SRC`, the CRC in upper-case hex.
#[optimize(size)]
pub fn source_file(r: SourceRef) -> FileName {
    source_name(r.stem())
}

/// `source_file` by the stem alone, as `put` names it.
#[optimize(size)]
pub fn source_name(stem: Stem) -> FileName {
    let crc = stem.get();
    let hex = |n: u32| b"0123456789ABCDEF"[n as usize & 0xF];
    let stem: [u8; 8] = core::array::from_fn(|i| hex(crc >> (28 - 4 * i)));
    FileName::new(Dir::Tapes, &stem, b"SRC").expect("8 hex digits is a stem")
}
