// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn over_budget_loads_in_order() {
    // 48 dense slots, most of the arena between them.
    let (mut p, _) = full_dense_slots(48);
    let slots: Vec<(SlotId, u32)> = SlotId::ALL
        .into_iter()
        .filter_map(|s| p.pool().get(s).map(|e| (s, e.cost().bytes())))
        .collect();
    let all_slots: u32 = slots.iter().map(|x| x.1).sum();
    let cost = |frames: u32| Cost::of(16 + DESC_LEN + 3 * frames.div_ceil(2) as usize).bytes();
    // Part 1's source takes the room left and 3 KB more: the last slots
    // don't fit, then a small source might, and a large one won't.
    let left_after = ARENA_BYTES as u32 - all_slots;
    let big = 2 * (left_after + 3_000) / 3;
    let (part_src, part_data) = source(1, big, "PART");
    let (small, small_data) = source(2, 64, "SMALL");
    let (other, other_data) = source(3, 20_000, "OTHER");

    let mut s = MemStore::new(1);
    for (h, d) in [
        (&part_src, &part_data),
        (&small, &small_data),
        (&other, &other_data),
    ] {
        put_source(&mut s, h, d);
    }
    // In RAM only the refs: the arena couldn't hold all three.
    for h in [&other, &small, &part_src] {
        p.source_absent(h.sref).unwrap();
    }
    p.edit_part(PartId::ALL[0]).sound.source = Some(part_src.sref.into());
    p.edit_part(PartId::ALL[3]).sound.source = Some(part_src.sref.into());
    // An older project on both sides first: the load picks this one's
    // side, A, after checking B too, and plans by A's pass 1, not B's.
    let (mut older, _) = full_dense_slots(48);
    for _ in 0..2 {
        let note = save_at(&mut Card::new(), &mut s, &mut older, 1);
        assert!(matches!(note, ProjectNote::Saved(_)), "{note:?}");
    }

    let (q, note) = round_trip(&mut s, &mut p);
    let tok = &mut q.pool().table().reader().expect("one reader");

    // The model: Part 1's source, then the slots by index, then the rest,
    // each taken if it still fits.
    let mut left = ARENA_BYTES as u32 - cost(big);
    let mut kept = Vec::new();
    for &(slot, c) in &slots {
        if c <= left {
            left -= c;
            kept.push(slot);
        }
    }
    let dropped_slots = slots.len() - kept.len();
    assert!(dropped_slots > 0, "some slots don't fit");
    let mut dropped_src = 0;
    for (h, d) in [(&small, &small_data), (&other, &other_data)] {
        let want = held(h, d);
        if cost(h.sref.frames) <= left {
            left -= cost(h.sref.frames);
            assert_eq!(arena_bytes(&q, tok, h.sref), Some(want), "{h:?}");
        } else {
            dropped_src += 1;
            let id = q.pool().find_source(h.sref).expect("the ref kept");
            assert!(q.pool().source(id).unwrap().absent());
        }
    }
    assert!(dropped_src >= 1, "OTHER didn't fit");
    assert_eq!(
        arena_bytes(&q, tok, part_src.sref),
        Some(held(&part_src, &part_data)),
        "Part 1's source first"
    );
    for s in SlotId::ALL {
        let loaded = q.pool().get(s).map(|e| e.bytes().to_vec());
        let want = kept
            .contains(&s)
            .then(|| p.pool().get(s).unwrap().bytes().to_vec());
        assert_eq!(loaded, want, "slot {s:?}");
    }
    assert!(q.pool().used().bytes() <= ARENA_BYTES as u32);
    let note = note.expect("a note");
    assert_eq!(
        note,
        ProjectNote::DidntFit {
            sounds: dropped_slots as u8,
            sources: dropped_src,
        }
    );
    assert_eq!(
        note.line().as_str(),
        format!("LOADED · {dropped_slots} SOUNDS, {dropped_src} SRC DIDN'T FIT")
    );
    assert_eq!(q.meta().saved_crc(), None, "a save would write less");
}

/// Review Focus 5: a ref whose file is missing loads absent, costs nothing,
/// leaves its Part silent, and a save writes it back as it was.
#[test]
fn missing_source_ref_survives_save() {
    let (mut p, _) = Project::boxed();
    let (gone, _) = source(9, 4_000, "GONE");
    let (here, here_data) = source(8, 4_000, "HERE");
    let mut s = MemStore::new(1);
    put_source(&mut s, &here, &here_data);
    p.source_absent(gone.sref).unwrap();
    p.source_absent(here.sref).unwrap();
    p.edit_part(PartId::ALL[1]).sound.source = Some(gone.sref.into());
    let (mut q, note) = round_trip(&mut s, &mut p);
    let tok = &mut q.pool().table().reader().expect("one reader");
    assert_eq!(
        note,
        Some(ProjectNote::SourcesMissing(1)),
        "named, not a budget note"
    );
    let id = q.pool().find_source(gone.sref).expect("the ref kept");
    let e = q.pool().source(id).unwrap();
    assert!(e.absent());
    assert_eq!(e.cost(), Cost::default());
    assert_eq!(arena_bytes(&q, tok, gone.sref), None, "Part 2 silent");
    assert_eq!(
        arena_bytes(&q, tok, here.sref),
        Some(held(&here, &here_data))
    );
    assert_eq!(
        q.pool().source_used(),
        Cost::of(16 + DESC_LEN + here_data.len())
    );

    let file = |s: &mut MemStore, side: Side| {
        let vol = s.mount().unwrap();
        let mut c = Bytes(Vec::new());
        s.read(
            vol,
            project_file(ProjectId::new(1).unwrap()).side(side),
            &mut c,
        )
        .unwrap();
        c.0
    };
    let first = pool_sources(&file(&mut s, Side::A));
    // Saved over its own file: side B.
    assert!(matches!(
        save_at(&mut Card::new(), &mut s, &mut q, 1),
        ProjectNote::Saved(_)
    ));
    let again = pool_sources(&file(&mut s, Side::B));
    assert_eq!(first.len(), 2);
    assert_eq!(again, first, "PoolSource bytes identical");
}

/// Reading a source back: its descriptor, then its bytes, and a ref that
/// disagrees with the head is refused.
#[test]
fn read_source_checks_the_ref() {
    let (h, data) = source(4, 1_001, "ODD");
    let mut s = MemStore::new(1);
    put_source(&mut s, &h, &data);
    let mut out = vec![0; DESC_LEN + data.len()];
    let mut card = Card::new();
    let n = card
        .run(&mut s, |s, r| read_source_into(s, r, h.sref, &mut out))
        .unwrap()
        .result
        .unwrap();
    assert_eq!(n, out.len());
    assert_eq!(out, held(&h, &data));
    for wrong in [
        SourceRef {
            frames: h.sref.frames + 1,
            ..h.sref
        },
        SourceRef {
            rate: 32_000,
            ..h.sref
        },
    ] {
        // The same file (the stem is the CRC), named by a ref that lies
        // about it.
        assert_eq!(source_file(wrong), source_file(h.sref));
        let mut c = Card::new();
        let r = c
            .run(&mut s, |s, r| read_source_into(s, r, wrong, &mut out))
            .unwrap()
            .result;
        assert!(r.is_err(), "{wrong:?}");
    }
    let mut short = vec![0; DESC_LEN + data.len() - 1];
    let r = card
        .run(&mut s, |s, r| read_source_into(s, r, h.sref, &mut short))
        .unwrap()
        .result;
    assert!(r.is_err(), "out too short");
    assert_eq!(FileKind::Source as u8, 6);
}

/// An unsealed file that verifies (a write cut at its seal, or a host copy
/// that dropped the read-only attribute) is sealed as it is: Present,
/// never deleted and written again.
#[test]
fn a_whole_unsealed_source_is_sealed_not_rewritten() {
    let (head, data) = source(32, 1_000, "COPY");
    let mut store = MemStore::new(1);
    put_raw(&mut store, &head, &data);
    let vol = store.mount().unwrap();
    // Unsealed: a raw write goes through.
    store
        .write(vol, source_file(head.sref), &mut |writer| writer.put(b"x"))
        .unwrap();
    put_raw(&mut store, &head, &data);
    let wrote = Card::new()
        .run(&mut store, |card, ready| {
            write_source(card, ready, &head, &data)
        })
        .unwrap()
        .result;
    assert_eq!(wrote, Ok(Wrote::Present));
    let raw = store.write(vol, source_file(head.sref), &mut |writer| writer.put(b"x"));
    assert_eq!(raw, Err(StoreError::ReadOnly), "sealed now");
}

/// A `PoolSource` that finds no free source slot in pass 2 is lost from
/// the project, so the load is lossy and counts it. (Pass 2 drains the
/// old sources first, so a load proper never gets here.)
#[test]
fn a_ref_with_no_slot_is_lossy() {
    let (mut project, _) = Project::boxed();
    for crc in 0..32 {
        project
            .source_store(sref(0x100 + crc, 64), &[1; 40])
            .unwrap();
    }
    let mut decoder = ProjectDecoder::new_for_test(&mut project);
    let fx = Event::Record(ReadTag::Known(RecordTag::Fx), &[]);
    assert_eq!(decoder.apply(fx), Ok(()));
    let bytes = sref(0x999, 64).to_bytes();
    let event = Event::Record(ReadTag::Known(RecordTag::PoolSource), &bytes);
    assert_eq!(decoder.apply(event), Ok(()));
    assert!(decoder.lossy(), "a save would drop the ref");
}

/// Pass 1 plans only the refs `/CHIMERA/TAPES` lists: a Part's source
/// missing from the card takes no room, so no Sound gives way to it.
#[test]
fn a_missing_part_source_pushes_no_sound_out() {
    let (mut project, _) = full_dense_slots(48);
    let sounds = project.pool().sound_count();
    let left = ARENA_BYTES as u32 - project.pool().used().bytes();
    // Would take the room left and 3 KB more.
    let (gone, _) = source(33, 2 * (left + 3_000) / 3, "GONE");
    project.source_absent(gone.sref).unwrap();
    project.edit_part(PartId::ALL[0]).sound.source = Some(gone.sref.into());
    let mut store = MemStore::new(1);
    let (loaded, note) = round_trip(&mut store, &mut project);
    assert_eq!(
        note,
        Some(ProjectNote::SourcesMissing(1)),
        "nothing didn't fit"
    );
    assert_eq!(loaded.pool().sound_count(), sounds);
    let id = loaded.pool().find_source(gone.sref).expect("the ref kept");
    assert!(loaded.pool().source(id).unwrap().absent());
    assert!(loaded.meta().saved_crc().is_some());
}

/// A source whose cost is exactly the room the slots leave is taken.
#[test]
fn a_source_that_fits_exactly_loads() {
    let (mut project, _) = full_dense_slots(8);
    let left = ARENA_BYTES as u32 - project.pool().used().bytes();
    let pairs = (left - 16 - DESC_LEN as u32) / 3;
    let (head, data) = source(34, 2 * pairs, "EXACT");
    let cost = Cost::of(16 + DESC_LEN + data.len()).bytes();
    assert_eq!(cost, left, "fills the arena to the byte");
    let mut store = MemStore::new(1);
    put_source(&mut store, &head, &data);
    project.source_absent(head.sref).unwrap();
    let (loaded, note) = round_trip(&mut store, &mut project);
    let tok = &mut loaded.pool().table().reader().expect("one reader");
    assert_eq!(note, None);
    assert_eq!(
        arena_bytes(&loaded, tok, head.sref),
        Some(held(&head, &data))
    );
    assert_eq!(loaded.pool().free(), Cost::default());
}
