// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A card fault reading one source ends the load's source reads: the
/// rest stay absent, and the project still loads.
#[test]
fn a_card_fault_ends_the_source_reads() {
    let mut s = odd();
    let (mut p, _) = Project::boxed();
    let mut refs = Vec::new();
    for seed in 0..3 {
        let (h, d) = source(20 + seed, 600, "SRC");
        put_source(&mut s.store, &h, &d);
        p.source_absent(h.sref).unwrap();
        refs.push(h.sref);
    }
    assert!(matches!(
        save_at(&mut Card::new(), &mut s, &mut p, 1),
        ProjectNote::Saved(_)
    ));
    s.hook.fail_reads = true;
    let (mut q, t) = Project::boxed();
    let vol = s.mount().unwrap();
    let id = ProjectId::new(1).unwrap();
    let go = ReplaceGuard::check(&q, t, ProjectSource::File { id, vol }).expect("no prompt");
    let out = load_project(&mut Card::new(), &mut s, &mut q, go, &LoadLink::new());
    assert!(out.swap.is_some(), "{:?}", out.note);
    assert_eq!(s.hook.tape_reads, 1, "one fault, no more reads");
    assert_eq!(q.pool().source_used(), Cost::default());
    // Reported as the card's fault, not as missing (private #372).
    for r in refs {
        let id = q.pool().find_source(r).unwrap();
        assert_eq!(q.pool().absence(id), Some(Absence::ReadFailed));
        let state = SourceState::of(&TapeEngineParams::default(), Some(r), q.pool());
        assert_eq!(state, SourceState::Absent(Absence::ReadFailed));
    }
}

/// An absent source says why (private #279, private #372): no file on the card is
/// SOURCE NOT ON CARD; a damaged one, SOURCE MISSING.
#[test]
fn absent_sources_say_why() {
    let mut s = odd();
    let (mut p, _) = Project::boxed();
    let (on, d) = source(30, 600, "ON");
    let (off, _) = source(31, 600, "OFF");
    put_source(&mut s.store, &on, &d);
    s.hook.garble = true;
    let (bad, bd) = source(32, 600, "BAD");
    let _ = Card::new().run(&mut s, |s, r| write_source(s, r, &bad, &bd));
    s.hook.garble = false;
    for r in [on.sref, off.sref, bad.sref] {
        p.source_absent(r).unwrap();
    }
    assert!(matches!(
        save_at(&mut Card::new(), &mut s, &mut p, 1),
        ProjectNote::Saved(_)
    ));
    let (mut q, t) = Project::boxed();
    let vol = s.mount().unwrap();
    let id = ProjectId::new(1).unwrap();
    let go = ReplaceGuard::check(&q, t, ProjectSource::File { id, vol }).expect("no prompt");
    let _ = load_project(&mut Card::new(), &mut s, &mut q, go, &LoadLink::new());
    let why = |r| q.pool().absence(q.pool().find_source(r).unwrap());
    assert_eq!(why(on.sref), None, "held");
    assert_eq!(why(off.sref), Some(Absence::NotOnCard));
    assert_eq!(why(bad.sref), Some(Absence::Missing));
    let text = |r| {
        let mut b = chimera_core::ui::fmt::FmtBuf::new();
        SourceState::of(&TapeEngineParams::default(), Some(r), q.pool()).text(&mut b);
        b.as_str().to_string()
    };
    assert_eq!(text(off.sref), "SOURCE NOT ON CARD");
    assert_eq!(text(bad.sref), "SOURCE MISSING");
}

/// `PoolSource` rules: only between `Fx`'s blocks and the first `Slot`; a
/// 9-byte payload is Bounds, a ref twice is Corrupt, a 33rd is Bounds, and
/// one before `Fx` or past the Parts is Corrupt.
#[test]
fn pool_source_rules() {
    let (p, _) = Project::boxed();
    let body = records(&encode_project(&p));
    // `p`'s records with `at` before `Fx`, `mid` after `Fx`'s blocks and
    // `end` after ORBIT's.
    let file = |at: &[Vec<u8>], mid: &[Vec<u8>], end: &[Vec<u8>]| {
        let h = Header {
            kind: FileKind::Project,
            generation: Generation::FIRST,
            name: Some(p.meta().name()),
        };
        let pool = |w: &mut RecordWriter<'_>, rs: &[Vec<u8>]| {
            rs.iter().try_for_each(|r| w.put(RecordTag::PoolSource, r))
        };
        let slot = body
            .iter()
            .position(|(t, _)| *t == ReadTag::Known(RecordTag::Slot))
            .unwrap();
        let mut sink = VecSink(Vec::new());
        write_file(&mut sink, &h, &mut |w| {
            pool(w, at)?;
            for (i, (t, payload)) in body.iter().enumerate() {
                if i == slot {
                    pool(w, mid)?;
                }
                let ReadTag::Known(t) = *t else {
                    unreachable!()
                };
                w.put(t, payload)?;
            }
            pool(w, end)
        })
        .unwrap();
        sink.0
    };
    let r = |i: u32| sref(i, 64).to_bytes().to_vec();
    let decode = |bytes: Vec<u8>| decode_project(&bytes, &mut Project::boxed().0);
    assert_eq!(decode(file(&[], &[], &[])), Ok(()));
    assert_eq!(
        decode(file(&[], &[r(1)[..9].to_vec()], &[])),
        Err(FileError::Bounds)
    );
    assert_eq!(
        decode(file(&[], &[r(1), r(1)], &[])),
        Err(FileError::Corrupt)
    );
    let all: Vec<Vec<u8>> = (0..32).map(r).collect();
    assert_eq!(decode(file(&[], &all, &[])), Ok(()));
    let over: Vec<Vec<u8>> = (0..33).map(r).collect();
    assert_eq!(decode(file(&[], &over, &[])), Err(FileError::Bounds));
    assert_eq!(
        decode(file(&[r(1)], &[], &[])),
        Err(FileError::Corrupt),
        "before Fx"
    );
    assert_eq!(
        decode(file(&[], &[], &[r(1)])),
        Err(FileError::Corrupt),
        "past ORBIT"
    );
}

/// A torn file listed in `/CHIMERA/TAPES` (shorter than a whole one) is
/// planned as missing: a Part's source cut short pushes no Sound out.
#[test]
fn a_torn_part_source_pushes_no_sound_out() {
    let (mut project, _) = full_dense_slots(48);
    let sounds = project.pool().sound_count();
    let left = ARENA_BYTES as u32 - project.pool().used().bytes();
    let (torn, torn_data) = source(36, 2 * (left + 3_000) / 3, "TORN");
    let mut store = MemStore::new(1);
    put_raw(&mut store, &torn, &torn_data);
    let vol = store.mount().unwrap();
    let mut whole = Bytes(Vec::new());
    store.read(vol, source_file(torn.sref), &mut whole).unwrap();
    let cut = whole.0.len() / 2;
    store
        .write(vol, source_file(torn.sref), &mut |writer| {
            writer.put(&whole.0[..cut])
        })
        .unwrap();
    project.source_absent(torn.sref).unwrap();
    project.edit_part(PartId::ALL[0]).sound.source = Some(torn.sref.into());
    let (loaded, note) = round_trip(&mut store, &mut project);
    assert_eq!(note, Some(ProjectNote::SourcesMissing(1)));
    assert_eq!(loaded.pool().sound_count(), sounds, "every Sound");
    let id = loaded.pool().find_source(torn.sref).expect("the ref kept");
    assert!(loaded.pool().source(id).unwrap().absent());
}

/// A listed file of a whole file's length that fails its check (other
/// bytes) reads as missing, and the note counts it.
#[test]
fn a_damaged_source_is_named_missing() {
    let (mut project, _) = Project::boxed();
    let (head, data) = source(37, 1_000, "DAMAGED");
    let mut flipped = data.clone();
    flipped[10] ^= 1;
    let mut store = MemStore::new(1);
    put_raw(&mut store, &head, &flipped);
    project.source_absent(head.sref).unwrap();
    let (loaded, note) = round_trip(&mut store, &mut project);
    assert_eq!(note, Some(ProjectNote::SourcesMissing(1)));
    let id = loaded.pool().find_source(head.sref).expect("the ref kept");
    assert!(loaded.pool().source(id).unwrap().absent());
}
