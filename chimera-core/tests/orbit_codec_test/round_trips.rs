// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Every scene and `live`, with drift, seeds, a cluster chord, a CUSTOM
/// set and the tempo, bit for bit; a switch waiting is saved landed; each
/// record under `MAX_RECORD_LEN`.
#[test]
fn orbit_records_round_trip() {
    let p = rich();
    let bytes = encode(&p);
    for (tag, payload) in orbit_records(&bytes) {
        assert!(payload.len() < MAX_RECORD_LEN, "{tag:#x}");
    }
    let q = loaded(&bytes);
    let (a, b) = (p.orbit(), q.orbit());
    // Saved as landed: slot 6 playing, `live` its copy.
    assert_eq!(b.current(), S[5]);
    assert_eq!(b.queued(), None);
    assert_eq!(*b.live(), *a.scene(S[5]));
    for n in S {
        assert_eq!(b.scene(n), a.scene(n), "slot {}", n.get() + 1);
    }
    assert_eq!(b.bpm, a.bpm);
    assert_eq!(b.saved().bits(), a.saved().bits());
    assert_eq!(b.saved().bits(), 0xFF);
    assert_eq!(encode(&q), bytes);

    // Nothing queued: `live` itself, its cluster and seed.
    let current = a.current();
    let mut p = p;
    p.orbit_mut().queue(current);
    let live = *p.orbit().live();
    let q = loaded(&encode(&p));
    same(&p, &q);
    assert_eq!(*q.orbit().live(), live);
    assert_eq!(
        q.orbit().live().chords.played[1],
        Chord::from_notes(&notes(&[60, 61, 62]))
    );
    assert_eq!(q.orbit().live().seed, 0xCAFE_F00D);
    assert_eq!(scene_drift(q.orbit().live()), scene_drift(&live));
}

/// The records follow Part 6, land in the song and leave Part 6's Sound
/// as it was. Before the six Parts, an ORBIT record is `Corrupt`.
#[test]
fn orbit_records_after_part_six_reach_orbit() {
    let p = rich();
    let (_, recs) = records(&encode(&p));
    let first = recs.iter().position(|r| is_orbit(r.0)).expect("ORBIT's");
    let last_part = recs.iter().rposition(|r| r.0 == PART).unwrap();
    assert_eq!(recs[last_part].1[0], 5);
    assert!(first > last_part);
    assert!(recs[first..].iter().all(|r| is_orbit(r.0)), "ORBIT's last");
    // Per scene: the blocks, the notes, the chords, the set.
    let kinds: Vec<u16> = recs[first..first + 20].iter().map(|r| r.0).collect();
    let mut want = vec![RecordTag::OrbitBlock.code(); 6];
    want.extend([RecordTag::OrbitNotes.code(); 5]);
    want.extend([RecordTag::OrbitChord.code(); 8]);
    want.push(RecordTag::OrbitScale.code());
    assert_eq!(kinds, want);
    let tail: Vec<u16> = recs[recs.len() - 2..].iter().map(|r| r.0).collect();
    assert_eq!(tail, [RecordTag::Orbit.code(), RecordTag::Tempo.code()]);

    let q = loaded(&encode(&p));
    let six = PartId::ALL[5];
    assert!(q.part(six).sound.bits_eq(&p.part(six).sound));
    assert_eq!(q.part(six).mix, p.part(six).mix);
    assert_eq!(q.orbit().bpm, p.orbit().bpm);

    for tag in ORBIT_TAGS {
        let payload = recs.iter().find(|r| r.0 == tag.code()).unwrap().1.clone();
        // Before FX, and between Parts 3 and 4.
        let parts: Vec<usize> = recs
            .iter()
            .enumerate()
            .filter(|r| r.1.0 == PART)
            .map(|r| r.0)
            .collect();
        for at in [0, parts[3]] {
            let f = edited(&p, |r| r.insert(at, (tag.code(), payload.clone())));
            assert_eq!(
                decode(&f, &mut new_project()),
                Err(FileError::Corrupt),
                "{tag:?} at {at}"
            );
        }
    }
}

/// A Sound file holding an ORBIT record is `Corrupt`.
#[test]
fn orbit_records_are_corrupt_in_a_sound() {
    let f = common::codec_util::encode(&Sound::init(chimera_core::params::EngineType::Algo));
    let (h, all) = records(&f);
    for tag in ORBIT_TAGS {
        let mut recs = all.clone();
        recs.insert(1, (tag.code(), vec![0; 4]));
        assert_eq!(
            common::codec_util::decode(&rebuild(&h, &recs)).unwrap_err(),
            FileError::Corrupt,
            "{tag:?}"
        );
    }
}

/// A load, then a save with the scenes untouched: the same ORBIT bytes.
#[test]
fn orbit_records_survive_a_resave() {
    let mut p = rich();
    let current = p.orbit().current();
    p.orbit_mut().queue(current);
    let bytes = encode(&p);
    let q = loaded(&bytes);
    let again = encode(&q);
    assert_eq!(orbit_records(&again), orbit_records(&bytes));
    assert_eq!(again, bytes);
}

/// The projects-core v1 fixture, saved before ORBIT: neutral scenes, 120
/// BPM, slot 1 playing, nothing saved.
#[test]
fn a_file_without_orbit_loads_neutral() {
    let f = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/v1/project.prj"
    ))
    .unwrap();
    assert!(orbit_records(&f).is_empty());
    let q = loaded(&f);
    let o = q.orbit();
    assert_eq!(*o.live(), Scene::neutral());
    for n in S {
        assert_eq!(*o.scene(n), Scene::neutral());
    }
    assert_eq!(o.bpm, Bpm::DEFAULT);
    assert_eq!((o.current(), o.queued(), o.saved().bits()), (S[0], None, 0));
}
