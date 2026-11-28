// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const ORBIT_FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/v1/orbit.prj");

/// Run once with `FIXTURE_WRITE=1 cargo test -p chimera-core --test
/// orbit_codec_test -- --ignored`, then commit the files: the fixture is
/// frozen from there on, never rewritten. It also writes NEW, the fuzz
/// seed beside it (`just fuzz` copies both into the corpus).
#[test]
#[ignore]
fn write_orbit_fixture() {
    assert!(
        std::env::var_os("FIXTURE_WRITE").is_some(),
        "FIXTURE_WRITE=1"
    );
    for (path, bytes) in [
        (ORBIT_FIXTURE, encode(&fixture_project())),
        (NEW_SEED, encode(&new_project())),
    ] {
        let path = std::path::Path::new(path);
        if !path.exists() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
    }
}

const NEW_SEED: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/fuzz/seeds/decode_project/new.prj"
);

/// The frozen fixture (ADR 0045 § Fixtures). The raw payloads below are
/// literals copied from the file: they pin the frozen bytes, so a later
/// reader must keep loading them; they exercise no encoder. Then the song
/// the file loads, field by field, and the same ORBIT records written back.
#[test]
fn the_orbit_fixture_loads_as_frozen() {
    let f = std::fs::read(ORBIT_FIXTURE).unwrap();
    assert_eq!(f.len(), 26_379);
    let recs = orbit_records(&f);
    let payload = |tag: RecordTag, head: &[u8]| recs[find(&recs, tag, head)].1.clone();
    // OrbitBlock: scene, block code 27, then (id, f32 or code u32)*: KEY A
    // (code 9), SCALE MINOR (1), BARS 4 (3.0), SEGS 4 (3.0).
    assert_eq!(
        payload(RecordTag::OrbitBlock, &[LIVE, 27]),
        [
            8, 27, 0, 9, 0, 0, 0, 1, 1, 0, 0, 0, 2, 0, 0, 64, 64, 3, 0, 0, 64, 64
        ]
    );
    // OrbitNotes: scene, ring, mask u32, pool length, pool, 32 steps.
    #[rustfmt::skip]
    let ring2 = [
        8, 1, 82, 0, 0, 0, 3, 62, 69, 72,
        61, 66, 71, 76, 62, 67, 72, 77, 63, 68, 73, 78, 64, 69, 74, 60,
        65, 70, 75, 61, 66, 71, 76, 62, 67, 72, 77, 63, 68, 73, 78, 64,
    ];
    assert_eq!(payload(RecordTag::OrbitNotes, &[LIVE, 1]), ring2);
    #[rustfmt::skip]
    let ring1 = [
        8, 0, 3, 0, 0, 0, 8, 24, 26, 33, 33, 41, 43, 45, 45,
        36, 41, 46, 51, 37, 42, 47, 52, 38, 43, 48, 53, 39, 44, 49, 54,
        40, 45, 50, 36, 41, 46, 51, 37, 42, 47, 52, 38, 43, 48, 53, 39,
    ];
    assert_eq!(payload(RecordTag::OrbitNotes, &[LIVE, 0]), ring1);
    // OrbitChord: scene, segment, degree VI (5), played, bass C, tones
    // C C# D.
    assert_eq!(
        payload(RecordTag::OrbitChord, &[LIVE, 1]),
        [8, 1, 5, 1, 0, 7, 0]
    );
    // OrbitScale: slot 4's CUSTOM set, the root, a minor third, a tritone.
    assert_eq!(payload(RecordTag::OrbitScale, &[3]), [3, 0b100_1001, 0]);
    // Orbit: slot 1 playing, then the seeds, slots 1–8 and `live`.
    let mut orbit = vec![0];
    orbit.extend(0x0B17_0001u32.to_le_bytes());
    for n in 1..8u32 {
        orbit.extend((0x5EED_0000 + n).to_le_bytes());
    }
    orbit.extend(0xCAFE_F00Du32.to_le_bytes());
    assert_eq!(payload(RecordTag::Orbit, &[]), orbit);
    // Tempo: 97.0 as f32 LE.
    assert_eq!(payload(RecordTag::Tempo, &[]), [0, 0, 194, 66]);

    let (q, lossy) = loaded_lossy(&f);
    assert!(!lossy, "a whole file");
    let o = q.orbit();
    assert_eq!(
        (o.current(), o.queued(), o.saved().bits(), o.bpm.get()),
        (S[0], None, 0xFF, 97)
    );
    let live = o.live();
    assert_eq!(
        (live.chords.tonic, live.chords.scale),
        (PitchClass::A, ScaleKind::Minor)
    );
    assert_eq!(
        live.chords.played[1],
        Chord::from_notes(&notes(&[60, 61, 62]))
    );
    // A file from before ADR 0083: `live` loads past slot 1 as stored,
    // and slot 1 stays as stored (its edits restart on a landing).
    let seeds: Vec<u32> = S
        .iter()
        .map(|&n| o.scene(n).seed)
        .chain([live.seed])
        .collect();
    assert_eq!(
        seeds,
        [
            0x0B17_0001,
            0x5EED_0001,
            0x5EED_0002,
            0x5EED_0003,
            0x5EED_0004,
            0x5EED_0005,
            0x5EED_0006,
            0x5EED_0007,
            0xCAFE_F00D,
        ]
    );
    let steps = |r: usize| live.rings[r].ring.notes.map(|n| n.get());
    assert_eq!(steps(0)[..4], [36, 41, 46, 51]);
    assert_eq!(steps(1)[29..], [73, 78, 64]);
    let r2 = &live.rings[1].ring;
    assert_eq!(r2.hits_mask().bits(), 0b101_0010);
    assert_eq!(r2.pool.notes(), notes(&[62, 69, 72]));
    assert_eq!(o.scene(S[3]).chords.scale, ScaleKind::Custom);
    assert_eq!(o.scene(S[6]).chords.tonic, PitchClass::ALL[6]);
    // Written back: the same ORBIT bytes but slot 1's and the seeds'.
    let kept = |r: Vec<(u16, Vec<u8>)>| -> Vec<_> {
        r.into_iter()
            .filter(|(t, p)| *t != RecordTag::Orbit.code() && p.first() != Some(&0))
            .collect()
    };
    assert_eq!(kept(orbit_records(&encode(&q))), kept(recs.clone()));
}
