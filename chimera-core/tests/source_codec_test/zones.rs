// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A framed file whose CRC and length match its head, but whose head TAPE
/// can't play (too short), or a `ZoneSet` whose samples come with no
/// `SourceZones` record, reads as missing: nothing enters the arena.
#[test]
fn an_unplayable_head_reads_missing() {
    let (short, short_data) = source(30, 62, "SHORT");
    let (h, data) = source(31, 1_000, "ZONES");
    let zones = zone_set(&h, &data);
    for (what, head, body, err) in [
        ("62 frames", short, &short_data, FileError::Bounds),
        ("a ZoneSet with no zones", zones, &data, FileError::Corrupt),
    ] {
        let mut s = MemStore::new(1);
        put_raw(&mut s, &head, body);
        let mut out = vec![0; DESC_LEN + body.len()];
        let r = Card::new()
            .run(&mut s, |s, r| read_source_into(s, r, head.sref, &mut out))
            .unwrap()
            .result;
        assert_eq!(r, Err(LoadError::File(err).into()), "{what}");
    }
}

/// A project's zone set loads whole through pass 2: the arena holds its
/// descriptor, its layout and its samples, and costs what they take.
#[test]
fn a_zone_set_loads_with_its_layout() {
    use chimera_core::storage::{SourceLayout, SourceZones, Zone, write_descriptor, zone_set_crc};
    let zones: Vec<Zone> = (0..3)
        .map(|i| Zone {
            start: 500 * i,
            frames: 500,
            key: 48 + 12 * i as u8,
            root: 4_800 + 1_200 * i as u16,
            period_q16: 0,
        })
        .collect();
    let z = SourceZones::new(&zones).unwrap();
    let (plain, data) = source(38, 1_500, "TRON");
    let h = SourceHead {
        shape: Shape::ZoneSet,
        count: 3,
        sref: SourceRef {
            crc: zone_set_crc(&z, &data),
            ..plain.sref
        },
        ..plain
    };
    let mut s = MemStore::new(1);
    let w = Card::new().run(&mut s, |s, r| {
        chimera_core::storage::write_zone_set(s, r, &h, &z, &data)
    });
    assert_eq!(w.unwrap().result, Ok(Wrote::New));
    let l = SourceLayout::zoned(h, z).unwrap();
    let mut want = vec![0; l.held_len()];
    let at = write_descriptor(&l, &mut want);
    want[at..].copy_from_slice(&data);

    let (mut p, _) = Project::boxed();
    p.source_absent(h.sref).unwrap();
    let (q, note) = round_trip(&mut s, &mut p);
    assert_eq!(note, None);
    let tok = &mut q.pool().table().reader().expect("one reader");
    assert_eq!(arena_bytes(&q, tok, h.sref), Some(want));
    let id = q.pool().find_source(h.sref).unwrap();
    assert_eq!(
        q.pool().source(id).unwrap().cost(),
        Cost::of(16 + l.held_len())
    );
}

/// An unsealed file that verifies (a write cut at its seal, or a host copy
/// that dropped the read-only attribute) is sealed as it is: Present,
/// never deleted and written again.
#[test]
fn a_whole_unsealed_source_is_sealed_not_rewritten() {
    let (h, data) = source(32, 1_000, "COPY");
    let mut s = MemStore::new(1);
    put_raw(&mut s, &h, &data);
    let vol = s.mount().unwrap();
    // Unsealed: a raw write goes through.
    s.write(vol, source_file(h.sref), &mut |w| w.put(b"x"))
        .unwrap();
    put_raw(&mut s, &h, &data);
    let r = Card::new()
        .run(&mut s, |s, r| write_source(s, r, &h, &data))
        .unwrap()
        .result;
    assert_eq!(r, Ok(Wrote::Present));
    let raw = s.write(vol, source_file(h.sref), &mut |w| w.put(b"x"));
    assert_eq!(raw, Err(StoreError::ReadOnly), "sealed now");
}

/// A `PoolSource` that finds no free source slot in pass 2 is lost from
/// the project, so the load is lossy and counts it. (Pass 2 drains the
/// old sources first, so a load proper never gets here.)
#[test]
fn a_ref_with_no_slot_is_lossy() {
    let (mut p, _) = Project::boxed();
    for crc in 0..32 {
        p.source_store(sref(0x100 + crc, 64), &[1; 40]).unwrap();
    }
    let mut d = ProjectDecoder::new_for_test(&mut p);
    let fx = Event::Record(ReadTag::Known(RecordTag::Fx), &[]);
    assert_eq!(d.apply(fx), Ok(()));
    let r = sref(0x999, 64).to_bytes();
    let e = Event::Record(ReadTag::Known(RecordTag::PoolSource), &r);
    assert_eq!(d.apply(e), Ok(()));
    assert!(d.lossy(), "a save would drop the ref");
}

/// Pass 1 plans only the refs `/CHIMERA/TAPES` lists: a Part's source
/// missing from the card takes no room, so no Sound gives way to it.
#[test]
fn a_missing_part_source_pushes_no_sound_out() {
    let (mut p, _) = full_dense_slots(48);
    let sounds = p.pool().sound_count();
    let left = ARENA_BYTES as u32 - p.pool().used().bytes();
    // Would take the room left and 3 KB more.
    let (gone, _) = source(33, 2 * (left + 3_000) / 3, "GONE");
    p.source_absent(gone.sref).unwrap();
    p.edit_part(PartId::ALL[0]).sound.source = Some(gone.sref.into());
    let mut s = MemStore::new(1);
    let (q, note) = round_trip(&mut s, &mut p);
    assert_eq!(
        note,
        Some(ProjectNote::SourcesMissing(1)),
        "nothing didn't fit"
    );
    assert_eq!(q.pool().sound_count(), sounds);
    let id = q.pool().find_source(gone.sref).expect("the ref kept");
    assert!(q.pool().source(id).unwrap().absent());
    assert!(q.meta().saved_crc().is_some());
}

/// A source file is exactly `source_file_min_len` long as `write_source`
/// writes it, whatever its last record holds.
#[test]
fn a_written_source_is_its_min_len() {
    for frames in [64, 336, 337, 1_001, 20_000] {
        let (h, data) = source(35, frames, "LEN");
        let mut s = MemStore::new(1);
        put_source(&mut s, &h, &data);
        let vol = s.mount().unwrap();
        let mut sizes = Vec::new();
        s.list(vol, Dir::Tapes, &mut |_, n| sizes.push(n)).unwrap();
        assert_eq!(sizes, [source_file_min_len(h.sref).unwrap()], "{frames}");
    }
}

/// A torn file listed in `/CHIMERA/TAPES` (shorter than a whole one) is
/// planned as missing: a Part's source cut short pushes no Sound out.
#[test]
fn a_torn_part_source_pushes_no_sound_out() {
    let (mut p, _) = full_dense_slots(48);
    let sounds = p.pool().sound_count();
    let left = ARENA_BYTES as u32 - p.pool().used().bytes();
    let (torn, torn_data) = source(36, 2 * (left + 3_000) / 3, "TORN");
    let mut s = MemStore::new(1);
    put_raw(&mut s, &torn, &torn_data);
    let vol = s.mount().unwrap();
    let mut whole = Bytes(Vec::new());
    s.read(vol, source_file(torn.sref), &mut whole).unwrap();
    let cut = whole.0.len() / 2;
    s.write(vol, source_file(torn.sref), &mut |w| w.put(&whole.0[..cut]))
        .unwrap();
    p.source_absent(torn.sref).unwrap();
    p.edit_part(PartId::ALL[0]).sound.source = Some(torn.sref.into());
    let (q, note) = round_trip(&mut s, &mut p);
    assert_eq!(note, Some(ProjectNote::SourcesMissing(1)));
    assert_eq!(q.pool().sound_count(), sounds, "every Sound");
    let id = q.pool().find_source(torn.sref).expect("the ref kept");
    assert!(q.pool().source(id).unwrap().absent());
}

/// A source whose cost is exactly the room the slots leave is taken.
#[test]
fn a_source_that_fits_exactly_loads() {
    let (mut p, _) = full_dense_slots(8);
    let left = ARENA_BYTES as u32 - p.pool().used().bytes();
    let pairs = (left - 16 - DESC_LEN as u32) / 3;
    let (h, data) = source(34, 2 * pairs, "EXACT");
    let cost = Cost::of(16 + DESC_LEN + data.len()).bytes();
    assert_eq!(cost, left, "fills the arena to the byte");
    let mut s = MemStore::new(1);
    put_source(&mut s, &h, &data);
    p.source_absent(h.sref).unwrap();
    let (q, note) = round_trip(&mut s, &mut p);
    let tok = &mut q.pool().table().reader().expect("one reader");
    assert_eq!(note, None);
    assert_eq!(arena_bytes(&q, tok, h.sref), Some(held(&h, &data)));
    assert_eq!(q.pool().free(), Cost::default());
}

/// A listed file of a whole file's length that fails its check (other
/// bytes) reads as missing, and the note counts it.
#[test]
fn a_damaged_source_is_named_missing() {
    let (mut p, _) = Project::boxed();
    let (h, data) = source(37, 1_000, "DAMAGED");
    let mut flipped = data.clone();
    flipped[10] ^= 1;
    let mut s = MemStore::new(1);
    put_raw(&mut s, &h, &flipped);
    p.source_absent(h.sref).unwrap();
    let (q, note) = round_trip(&mut s, &mut p);
    assert_eq!(note, Some(ProjectNote::SourcesMissing(1)));
    let id = q.pool().find_source(h.sref).expect("the ref kept");
    assert!(q.pool().source(id).unwrap().absent());
}

/// The plan costs a zone set at its listed size, layout included: in an
/// arena a zone-set Part source fills to the byte, a small source after
/// it plans as not fitting, and the load is the plan.
#[test]
fn a_zone_set_plans_at_its_listed_size() {
    use chimera_core::storage::{SourceLayout, SourceZones, Zone, write_descriptor, zone_set_crc};
    let (mut p, _) = full_dense_slots(8);
    let left = ARENA_BYTES as u32 - p.pool().used().bytes();
    // 24 zones, the layout 216 B: the frames that fill `left` with it.
    let room = left as usize - 16 - DESC_LEN - 24 * 9;
    let total = 2 * (room / 3) as u32;
    let zones: Vec<Zone> = (0..24u32)
        .map(|i| Zone {
            start: 64 * i,
            frames: if i == 23 { total - 64 * 23 } else { 64 },
            key: 24 + 4 * i as u8,
            root: 3_600,
            period_q16: 0,
        })
        .collect();
    let z = SourceZones::new(&zones).unwrap();
    let (plain, data) = source(39, total, "TRON");
    let h = SourceHead {
        shape: Shape::ZoneSet,
        count: 24,
        sref: SourceRef {
            crc: zone_set_crc(&z, &data),
            ..plain.sref
        },
        ..plain
    };
    let l = SourceLayout::zoned(h, z).unwrap();
    assert_eq!(Cost::of(16 + l.held_len()).bytes(), left, "fills the arena");
    // Fits only beside a zone set costed without its layout.
    let (small, small_data) = source(40, 64, "SMALL");
    let mut s = MemStore::new(1);
    let w = Card::new().run(&mut s, |s, r| {
        chimera_core::storage::write_zone_set(s, r, &h, &z, &data)
    });
    assert_eq!(w.unwrap().result, Ok(Wrote::New));
    put_source(&mut s, &small, &small_data);
    // The small source takes the first id, so it reads first: only the
    // plan keeps it from the zone set's room.
    p.source_absent(small.sref).unwrap();
    p.source_absent(h.sref).unwrap();
    p.edit_part(PartId::ALL[0]).sound.source = Some(h.sref.into());
    let (q, note) = round_trip(&mut s, &mut p);
    assert_eq!(
        note,
        Some(ProjectNote::DidntFit {
            sounds: 0,
            sources: 1
        })
    );
    let mut want = vec![0; l.held_len()];
    let at = write_descriptor(&l, &mut want);
    want[at..].copy_from_slice(&data);
    let tok = &mut q.pool().table().reader().expect("one reader");
    assert_eq!(
        arena_bytes(&q, tok, h.sref),
        Some(want),
        "the Part's zone set"
    );
    let id = q.pool().find_source(small.sref).expect("the ref kept");
    assert!(q.pool().source(id).unwrap().absent());
    assert_eq!(q.pool().free(), Cost::default());
}

/// `[Plain, 1]` and 96 zero bytes; zlib's CRC-32 agrees.
const PLAIN_ZEROS: u32 = 0x3930_09AA;
/// `[Transwave, 2]` and the bytes 0..96; zlib's CRC-32 agrees.
const TRANSWAVE_RAMP: u32 = 0x2617_6512;

/// The stems are an on-card contract: a `Plain` and a `Transwave` CRC,
/// pinned. A change to the prefix, its order, or the hash renames every
/// `.SRC` on every card.
#[test]
fn source_crcs_are_pinned() {
    let ramp: Vec<u8> = (0..96u8).collect();
    assert_eq!(source_crc(WholeShape::Plain, 1, &[0; 96]), PLAIN_ZEROS);
    assert_eq!(source_crc(WholeShape::Transwave, 2, &ramp), TRANSWAVE_RAMP);
}
