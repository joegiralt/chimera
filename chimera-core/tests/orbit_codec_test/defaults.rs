// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A pool or hit mask that can't be one, a chord missing its bass or of
/// one tone, a degree past XII: each the default, never an error.
#[test]
fn bad_pool_mask_and_chord_take_defaults() {
    let p = new_project();
    let want = *p.orbit().live();
    let without = |tag: RecordTag, head: &[u8]| {
        *loaded(&edited(&p, |r| {
            let i = find(r, tag, head);
            r.remove(i);
        }))
        .orbit()
        .live()
    };
    let with = |tag: RecordTag, head: &[u8], change: &dyn Fn(&mut Vec<u8>)| {
        *loaded(&edited(&p, |r| {
            let i = find(r, tag, head);
            change(&mut r[i].1);
        }))
        .orbit()
        .live()
    };
    // Ring 1's notes: scene, ring, mask u32, pool length, pool, 32 steps.
    let ring1 = [LIVE, 0];
    let neutral_notes = without(RecordTag::OrbitNotes, &ring1);
    assert_ne!(neutral_notes.rings[0].ring.pool, want.rings[0].ring.pool);
    for (what, change) in [
        (
            "pool of 0",
            &(|p: &mut Vec<u8>| p[6] = 0) as &dyn Fn(&mut Vec<u8>),
        ),
        ("pool of 9", &|p: &mut Vec<u8>| p[6] = 9),
        ("pool note 128", &|p: &mut Vec<u8>| p[7] = 128),
    ] {
        let got = with(RecordTag::OrbitNotes, &ring1, change);
        assert_eq!(
            got.rings[0].ring.pool, neutral_notes.rings[0].ring.pool,
            "{what}"
        );
    }
    // A step note past 127 keeps the default at that step only.
    let got = with(RecordTag::OrbitNotes, &ring1, &|p: &mut Vec<u8>| {
        let at = p.len() - 32;
        p[at] = 200;
    });
    assert_eq!(
        got.rings[0].ring.notes[0],
        neutral_notes.rings[0].ring.notes[0]
    );
    assert_eq!(got.rings[0].ring.notes[1..], want.rings[0].ring.notes[1..]);
    assert_eq!(got.rings[0].ring.pool, want.rings[0].ring.pool);
    // Ring 2 (8 steps, 3 hits): a mask with a hit past STEPS, or with
    // another count, is the fill's own.
    let ring2 = [LIVE, 1];
    let laid = want.rings[1].ring.fill().mask();
    for (what, bits) in [("past STEPS", 0x0000_0107u32), ("4 hits", 0x0000_000F)] {
        let got = with(RecordTag::OrbitNotes, &ring2, &|p: &mut Vec<u8>| {
            p[2..6].copy_from_slice(&bits.to_le_bytes())
        });
        assert_eq!(got.rings[1].ring.hits_mask(), laid, "{what}");
        assert_eq!(got.rings[1].ring.pool, want.rings[1].ring.pool, "{what}");
    }
    // A mask moved, hits kept: taken.
    let got = with(RecordTag::OrbitNotes, &ring2, &|p: &mut Vec<u8>| {
        p[2..6].copy_from_slice(&0x0000_0007u32.to_le_bytes())
    });
    assert_eq!(got.rings[1].ring.hits_mask().bits(), 0x7);

    // Segment 2's chord: scene, seg, degree, played, bass, tones u16.
    let seg2 = [LIVE, 1];
    let cluster = |p: &mut Vec<u8>, bass: u8, tones: u16| {
        p[3] = 1;
        p[4] = bass;
        p[5..7].copy_from_slice(&tones.to_le_bytes());
    };
    let got = with(RecordTag::OrbitChord, &seg2, &|p: &mut Vec<u8>| {
        cluster(p, 0, 0b111)
    });
    assert_eq!(
        got.chords.played[1],
        Chord::from_notes(&notes(&[60, 61, 62])),
        "C C# D over C"
    );
    for (what, bass, tones) in [
        ("no bass", 0, 0b110),
        ("one tone", 0, 0b1),
        ("bass past B", 12, 0b111),
    ] {
        let got = with(RecordTag::OrbitChord, &seg2, &|p: &mut Vec<u8>| {
            cluster(p, bass, tones)
        });
        assert_eq!(got.chords.played[1], None, "{what}");
        assert_eq!(got.chords.degrees, want.chords.degrees, "{what}");
    }
    let got = with(RecordTag::OrbitChord, &seg2, &|p: &mut Vec<u8>| p[2] = 12);
    assert_eq!(got.chords.degrees[1], Scene::neutral().chords.degrees[1]);
    // Any other length: the record is skipped.
    for tag in [RecordTag::OrbitNotes, RecordTag::OrbitChord] {
        let got = with(tag, &[LIVE, 0], &|p: &mut Vec<u8>| p.push(0));
        let skipped = without(tag, &[LIVE, 0]);
        assert_eq!(got, skipped, "{tag:?}");
    }
    // A scene past `live`: skipped.
    let got = loaded(&edited(&p, |r| {
        let i = find(r, RecordTag::OrbitBlock, &[LIVE]);
        r[i].1[0] = 9;
    }));
    let (c, n) = (got.orbit().live().chords, Scene::neutral().chords);
    assert_eq!(
        (c.tonic, c.scale, c.bars, c.segs),
        (n.tonic, n.scale, n.bars, n.segs)
    );
}

/// The tempo's `f32` rounds and clamps into BPM's range; NaN is 120.
#[test]
fn tempo_decodes_by_rounding() {
    let p = new_project();
    for (v, want) in [
        (119.6f32, 120),
        (97.4, 97),
        (1000.0, 300),
        (12.0, 30),
        (f32::NAN, 120),
        (f32::INFINITY, 300),
        (f32::NEG_INFINITY, 30),
    ] {
        let f = edited(&p, |r| {
            let i = find(r, RecordTag::Tempo, &[]);
            r[i].1 = v.to_le_bytes().to_vec();
        });
        assert_eq!(loaded(&f).orbit().bpm.get(), want, "{v}");
    }
    let f = edited(&p, |r| {
        let i = find(r, RecordTag::Tempo, &[]);
        r[i].1 = vec![0; 3];
    });
    assert_eq!(loaded(&f).orbit().bpm, Bpm::DEFAULT);
}

/// SCALE MINOR → CUSTOM seeds the set as MINOR; edited to DORIAN's
/// notes it stays DORIAN through a save and load, whichever record
/// comes first (Task 9 review M6).
#[test]
fn a_custom_set_equal_to_a_named_scale_survives() {
    let dorian = ScaleKind::Dorian.scale(Scale::MAJOR);
    let mut p = new_project();
    let c = &mut p.orbit_mut().live_mut_for_test().chords;
    c.scale = ScaleKind::Minor;
    c.set(chimera_core::orbit::chords::ChordRing::SCALE, 10.0);
    assert_eq!((c.scale, c.custom), (ScaleKind::Custom, Scale::MINOR));
    c.custom = dorian;
    let q = loaded(&encode(&p));
    assert_eq!(q.orbit().live().chords.scale, ScaleKind::Custom);
    assert_eq!(q.orbit().live().chords.custom, dorian);
    // The set first, then the block.
    let f = edited(&p, |r| {
        let s = find(r, RecordTag::OrbitScale, &[LIVE]);
        let b = find(r, RecordTag::OrbitBlock, &[LIVE]);
        let set = r.remove(s);
        r.insert(b, set);
    });
    assert_eq!(loaded(&f).orbit().live().chords.custom, dorian);
}

/// A load writes every slot: a confirmation from before it refuses, and
/// the saved-slot mask is the file's.
#[test]
fn a_load_moves_every_slot_and_the_saved_mask() {
    let src = rich();
    let mut q = new_project();
    let asked: Vec<Confirmed<SceneSlot>> = S
        .iter()
        .map(|&n| Confirmed::<SceneSlot>::unasked(q.orbit(), n))
        .collect();
    decode(&encode(&src), &mut q).unwrap();
    assert_eq!(q.orbit().saved().bits(), 0xFF);
    for c in asked {
        assert_eq!(q.orbit_mut().overwrite_scene(c), Err(Refused::SlotChanged));
    }
    let asked = Confirmed::<SceneSlot>::unasked(q.orbit(), S[2]);
    decode(&encode(&new_project()), &mut q).unwrap();
    assert_eq!(q.orbit().saved().bits(), 1, "NEW: slot 1");
    assert_eq!(q.orbit_mut().clear_scene(asked), Err(Refused::SlotChanged));
}
