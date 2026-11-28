// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn source_ref_round_trips() {
    let r = sref(0xDEAD_BEEF, 123_457);
    let b = r.to_bytes();
    assert_eq!(b.len(), 10);
    assert_eq!(SourceRef::from_bytes(&b), Some(r));
    assert_eq!(SourceRef::from_bytes(&b[..9]), None);
    assert_eq!(SourceRef::from_bytes(&[0; 11]), None);

    // Through the pool and through a Sound file.
    let (mut p, _) = Project::boxed();
    let s = tape_sound(&mut p, "CHOIR", r);
    let got = p.pool().get(s).unwrap();
    assert_eq!(got.source_ref(), Some(r));
    let mut x = Sound::init(EngineType::Modal);
    x.source = Some(r.into());
    assert!(got.to_sound().source_ref() == Some(r));
    let back = common::codec_util::decode(&common::codec_util::encode(&x)).unwrap();
    assert!(back.bits_eq(&x));
    assert!(
        !back.bits_eq(&Sound::init(EngineType::Modal)),
        "the ref counts"
    );

    // A 9-byte payload is Bounds.
    let mut bytes = SoundName::new("BAD").unwrap().padded().to_vec();
    bytes.extend_from_slice(&[0x02, 0x80, 1, 0, 0]);
    bytes.extend_from_slice(&[0x16, 0x00, 9, 0]);
    bytes.extend_from_slice(&[0; 9]);
    let mut target = Sound::init(EngineType::Algo);
    assert_eq!(
        EncodedSound::new(&bytes).decode_into(&mut target),
        Err(FileError::Bounds)
    );
}

#[test]
fn choir_orphan() {
    let (mut p, t) = Project::boxed();
    let choir = store(&mut p, CHOIR);
    let cost = p.pool().source(choir).unwrap().cost();
    assert_eq!(cost.kib_label().as_str(), "41K");
    let slot = tape_sound(&mut p, "CHOIR", CHOIR);
    let p2 = PartId::ALL[1];
    load(&mut p, t, p2, slot);
    assert_eq!(p.part(p2).sound.source_ref(), Some(CHOIR));
    load(&mut p, t, p2, SlotId::ALL[0]);

    // Before the clear, the slot uses it: PURGE frees nothing.
    assert_eq!(p.purge_unused_sources(0), Purged::default());
    assert_eq!(p.orphaned_by_clear(slot), Some(cost));
    let name = p.pool().get(slot).unwrap().name();
    let words = browser::orphan_words(name, cost);
    assert_eq!(words.as_str(), "CHOIR 41K UNUSED");

    let used = p.pool().used();
    p.pool_clear(slot).unwrap();
    assert!(source_users(&p, choir).is_empty());
    assert!(p.pool().used() < used, "the Sound's bytes");
    let gap = p.pool().free();
    assert_eq!(
        p.purge_unused_sources(0),
        Purged {
            freed: cost,
            retired: 0
        }
    );
    quiet(&mut p);
    assert_eq!(
        p.pool().free(),
        Cost::of((gap.bytes() + cost.bytes()) as usize)
    );
    assert_eq!(pending(&p), Cost::default());

    // Part 2 still on CHOIR: the clear frees the Sound only.
    let (mut p, t) = Project::boxed();
    let choir = store(&mut p, CHOIR);
    let slot = tape_sound(&mut p, "CHOIR", CHOIR);
    load(&mut p, t, p2, slot);
    let other = p.pool().first_free().unwrap();
    save_part_to(&mut p, p2, other);
    assert_eq!(p.orphaned_by_clear(slot), None);
    let sources = p.pool().source_used();
    p.pool_clear(slot).unwrap();
    assert_eq!(p.purge_unused_sources(0), Purged::default());
    assert_eq!(p.pool().source_used(), sources);
    let u = source_users(&p, choir);
    assert!(u.parts.contains(p2) && u.has_sound(other));
}

/// 500 seeded sequences of stores, clears, Part loads and purges: each
/// purge frees exactly what a model says nothing references then.
#[test]
fn purge_recounts() {
    let (mut p, t) = Project::boxed();
    let refs: Vec<SourceRef> = (0..6).map(|i| sref(0x5000 + i, 400 + 300 * i)).collect();
    let cost = |r: &SourceRef| Cost::of(16 + audio(*r).len());
    let slots: Vec<SlotId> = SlotId::ALL[60..72].to_vec();
    // The model: the refs each written slot and each Part holds, and the
    // sources the pool holds.
    let mut in_slot: BTreeMap<SlotId, Option<SourceRef>> = BTreeMap::new();
    let mut in_part: [Option<SourceRef>; 6] = [None; 6];
    let mut held: Vec<SourceRef> = Vec::new();
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut rnd = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    for _ in 0..500 {
        for _ in 0..1 + rnd(10) {
            match rnd(5) {
                0 => {
                    let r = refs[rnd(6) as usize];
                    if !held.contains(&r) {
                        store(&mut p, r);
                        held.push(r);
                    }
                }
                1 => {
                    let s = slots[rnd(slots.len() as u64) as usize];
                    if p.users(s).is_empty() {
                        let r = (rnd(4) > 0).then(|| refs[rnd(6) as usize]);
                        let mut x = Sound::init(EngineType::Algo);
                        x.source = r.map(Into::into);
                        p.pool_store(s, &x).unwrap();
                        in_slot.insert(s, r);
                    }
                }
                2 => {
                    let s = slots[rnd(slots.len() as u64) as usize];
                    if p.pool_clear(s).is_ok() {
                        in_slot.remove(&s);
                    }
                }
                3 => {
                    let s = slots[rnd(slots.len() as u64) as usize];
                    let part = PartId::ALL[rnd(6) as usize];
                    let src = PartSource {
                        part,
                        from: PartFrom::Slot(s),
                    };
                    if p.pool().get(s).is_some()
                        && let Ok(c) = ReplaceGuard::check(&p, t, src)
                    {
                        p.replace_part(c).unwrap();
                        in_part[part.index()] = in_slot[&s];
                    }
                }
                _ => quiet(&mut p),
            }
        }
        let used: Vec<SourceRef> = in_slot
            .values()
            .chain(in_part.iter())
            .flatten()
            .copied()
            .collect();
        let want = held
            .iter()
            .filter(|r| !used.contains(r))
            .fold(Cost::default(), |a, r| a + cost(r));
        assert_eq!(p.unused_sources().cost, want);
        assert_eq!(p.purge_unused_sources(0).freed, want);
        held.retain(|r| used.contains(r));
        for r in &held {
            assert!(p.pool().find_source(*r).is_some());
        }
        quiet(&mut p);
        assert_eq!(pending(&p), Cost::default());
    }
}
