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
