// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Fuzz-ish: each kind of ORBIT record cut at every byte, and each bit of
/// it flipped. Never a panic, never an error: the Parts always load. The
/// song loaded is a fixed point (saved and loaded again it is itself), its
/// saved-slot mask is exactly the slots not neutral, and a cut record is
/// always a lossy load, the whole one never.
#[test]
fn damaged_orbit_records_never_cost_the_parts() {
    let p = rich();
    let (h, recs) = records(&encode(&p));
    let mut target = new_project();
    let mut kinds = 0;
    for tag in ORBIT_TAGS {
        // The last of its kind: `live`'s, or the song's.
        let i = recs.iter().rposition(|r| r.0 == tag.code()).unwrap();
        kinds += 1;
        let whole = recs[i].1.clone();
        let mut versions: Vec<Vec<u8>> = (0..=whole.len()).map(|n| whole[..n].to_vec()).collect();
        for byte in 0..whole.len() {
            for bit in 0..8 {
                let mut v = whole.clone();
                v[byte] ^= 1 << bit;
                versions.push(v);
            }
        }
        for v in versions {
            let cut = v.len() < whole.len();
            let is_whole = v == whole;
            let mut r = recs.clone();
            r[i].1 = v;
            let f = rebuild(&h, &r);
            assert!(check_project_decode(&f, &mut target), "{tag:?}");
            for id in PartId::ALL {
                assert!(target.part(id).sound.bits_eq(&p.part(id).sound));
            }
            let o = target.orbit();
            let mask = (0..8)
                .filter(|&n| !o.scene(S[n]).is_neutral())
                .fold(0, |m, n| m | 1 << n);
            assert_eq!(o.saved().bits(), mask, "{tag:?}");
            let (again, lossy) = loaded_lossy(&encode(&target));
            assert!(!lossy, "{tag:?}: written whole");
            assert_eq!(again.orbit(), target.orbit(), "{tag:?}: a fixed point");
            let lossy = common::codec_util::decode_project_lossy(&f, &mut target).unwrap();
            if cut {
                assert!(lossy, "{tag:?} cut");
            }
            if is_whole {
                assert!(!lossy, "{tag:?} whole");
            }
        }
    }
    assert_eq!(kinds, ORBIT_TAGS.len());
}

/// NEW saved and loaded sounds as NEW: the same events and the same
/// samples, sample for sample.
#[test]
fn new_sounds_the_same_after_a_save_and_load() {
    let mut a = OrbitRig::new();
    let mut b = OrbitRig::new();
    let bytes = encode(&b.project);
    let mut q = new_project();
    // Over anything: a rich project first.
    decode(&encode(&rich()), &mut q).unwrap();
    decode(&bytes, &mut q).unwrap();
    same(&a.project, &q);
    b.project = q;
    let mut events = (Vec::new(), Vec::new());
    for rig in [&mut a, &mut b] {
        rig.play(true);
    }
    for _ in 0..common::orbit::secs(9.0) {
        a.block();
        b.block();
        events.0.extend(a.sent.iter().copied());
        events.1.extend(b.sent.iter().copied());
    }
    assert!(!events.0.is_empty());
    assert_eq!(events.0, events.1);
    assert!(a.sum.iter().any(|x| x.abs() > 1e-3), "it sounds");
    assert!(
        a.sum
            .iter()
            .zip(&b.sum)
            .all(|(x, y)| x.to_bits() == y.to_bits()),
        "sample for sample"
    );
}

/// `OrbitSong::NEW` round-trips too: the in-place NEW and the constant
/// agree, and so does a file of it.
#[test]
fn new_song_round_trips() {
    let q = loaded(&encode(&new_project()));
    assert_eq!(*q.orbit(), OrbitSong::NEW);
    assert_eq!(q.orbit().saved().bits(), OrbitSong::NEW.saved().bits());
}

/// A captured chord, taken by the song, saves as exact tones.
#[test]
fn a_captured_chord_saves_as_its_tones() {
    let mut p = new_project();
    let mut c = Captured {
        count: 1,
        target: chimera_core::orbit::runner::Capture::Segment(2),
        scene: chimera_core::orbit::scene::SceneIdx::ALL[0],
        notes: [Note::new(0).unwrap(); 8],
        len: 4,
    };
    for (i, n) in [50u8, 64, 67, 73].into_iter().enumerate() {
        c.notes[i] = Note::new(n).unwrap();
    }
    p.orbit_mut().live_mut_for_test().take(&c);
    let played = p.orbit().live().chords.played[2].expect("taken");
    let q = loaded(&encode(&p));
    assert_eq!(q.orbit().live().chords.played[2], Some(played));
    assert_eq!(
        q.orbit().live().chords.played[2].unwrap().bass(),
        PitchClass::D
    );
}
