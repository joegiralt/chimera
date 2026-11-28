// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! ORBIT in the project file (spec § 8, Task 18): the eight slots and
//! `live`, drift and all, the seeds, the playing scene and the tempo, as
//! records after the six Parts. A bad record or value loads as the neutral
//! default; nothing in ORBIT's records can cost the Parts.

#[path = "../common/mod.rs"]
mod common;
#[path = "../screen/mod.rs"]
mod screen;

use chimera_core::block::Block;
use chimera_core::orbit::chords::ScaleKind;
use chimera_core::orbit::clock::Bpm;
use chimera_core::orbit::runner::Captured;
use chimera_core::orbit::scene::{OrbitSong, Refused, Scene, SceneIdx, SceneRing};
use chimera_core::preset::Sound;
use chimera_core::project::{Confirmed, PartId, Project, SceneSlot};
use chimera_core::storage::{FileError, MAX_RECORD_LEN, RecordTag};
use chimera_theory::{Chord, Note, PitchClass, Scale};
use common::codec_util::{check_project_decode, fix_crc};
use common::orbit::OrbitRig;
use common::project::{decode, encode, same};

mod damage;
mod defaults;
mod round_trips;

mod fixture;
mod lossy;
#[cfg(feature = "orbit")]
mod unit;

const S: [SceneIdx; 8] = SceneIdx::ALL;
const ORBIT_TAGS: [RecordTag; 6] = [
    RecordTag::Tempo,
    RecordTag::OrbitBlock,
    RecordTag::OrbitNotes,
    RecordTag::OrbitChord,
    RecordTag::Orbit,
    RecordTag::OrbitScale,
];
const PART: u16 = 0x8008;
/// `live`, as a record's scene byte.
const LIVE: u8 = 8;

/// A file's header and its records, `(tag, payload)`.
fn records(f: &[u8]) -> (Vec<u8>, Vec<(u16, Vec<u8>)>) {
    let end = f.len() - 4;
    let mut v = vec![];
    let mut p = 28;
    while p < end {
        let tag = u16::from_le_bytes([f[p], f[p + 1]]);
        let len = usize::from(u16::from_le_bytes([f[p + 2], f[p + 3]]));
        v.push((tag, f[p + 4..p + 4 + len].to_vec()));
        p += 4 + len;
    }
    (f[..28].to_vec(), v)
}

/// The header, the records and a fresh CRC.
fn rebuild(header: &[u8], recs: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut f = header.to_vec();
    for (tag, p) in recs {
        f.extend(tag.to_le_bytes());
        f.extend((p.len() as u16).to_le_bytes());
        f.extend(p);
    }
    f.extend([0; 4]);
    fix_crc(&mut f);
    f
}

fn is_orbit(tag: u16) -> bool {
    ORBIT_TAGS.iter().any(|t| t.code() == tag)
}

/// The file's ORBIT records, in order.
fn orbit_records(f: &[u8]) -> Vec<(u16, Vec<u8>)> {
    records(f).1.into_iter().filter(|r| is_orbit(r.0)).collect()
}

/// `encode(p)` with `change` applied to its records.
fn edited(p: &Project, change: impl FnOnce(&mut Vec<(u16, Vec<u8>)>)) -> Vec<u8> {
    let (h, mut recs) = records(&encode(p));
    change(&mut recs);
    rebuild(&h, &recs)
}

/// The index of the first record of `tag` whose payload starts `head`.
fn find(recs: &[(u16, Vec<u8>)], tag: RecordTag, head: &[u8]) -> usize {
    recs.iter()
        .position(|(t, p)| *t == tag.code() && p.starts_with(head))
        .unwrap_or_else(|| panic!("no {tag:?} {head:?}"))
}

/// `bytes` decoded over a fresh NEW.
fn loaded(bytes: &[u8]) -> Box<Project> {
    let (mut q, _) = Project::boxed();
    decode(bytes, &mut q).expect("loads");
    q
}

fn new_project() -> Box<Project> {
    Project::boxed().0
}

/// Each ring's drift as a scene holds it.
fn scene_drift(s: &Scene) -> Vec<(u32, Vec<u8>, Vec<u8>)> {
    s.rings
        .iter()
        .map(|r| {
            (
                r.ring.hits_mask().bits(),
                r.ring.pool.notes().iter().map(|n| n.get()).collect(),
                r.ring.notes.iter().map(|n| n.get()).collect(),
            )
        })
        .collect()
}

fn notes(n: &[u8]) -> Vec<Note> {
    n.iter().map(|&n| Note::new(n).unwrap()).collect()
}

/// NEW played until every ring has drifted (MUTATE 100), then: slots 2–8
/// each a variant with its own key, steps and seed, slot 4 on a CUSTOM
/// set, `live` with a played cluster (C C# D over C) on segment 2, at 97
/// BPM, slot 6 playing.
fn rich() -> Box<Project> {
    let mut rig = OrbitRig::new();
    rig.song().edit(&mut |s| {
        for r in &mut s.rings {
            r.set(SceneRing::MUTATE, 100.0);
            r.set(SceneRing::MUTE, 0.0);
        }
    });
    rig.ui.flush(&mut rig.project);
    let start = scene_drift(rig.project.orbit().live());
    rig.play(true);
    rig.run_loops(3);
    rig.play(false);
    rig.run(4);
    let live = *rig.project.orbit().live();
    // Rings 1, 2 and 5 can drift; 3 and 4 are one hit of one note.
    let drifted = scene_drift(&live);
    for r in [0, 1, 4] {
        assert_ne!(start[r], drifted[r], "ring {} drifted", r + 1);
    }
    let mut p = rig.project;
    for n in 1..8 {
        let mut s = live;
        s.chords.tonic = PitchClass::ALL[n];
        s.seed = 0x5EED_0000 + n as u32;
        s.rings[n % 5].set(SceneRing::STEPS, n as f32);
        if n == 3 {
            s.chords.scale = ScaleKind::Custom;
            s.chords.custom = Scale::custom(&[
                chimera_theory::Interval::UNISON,
                chimera_theory::Interval::MINOR_THIRD,
                chimera_theory::Interval::from_semitones(6),
            ]);
        }
        let song = p.orbit_mut();
        let was = *song.live();
        *song.live_mut_for_test() = s;
        let c = Confirmed::<SceneSlot>::unasked(song, S[n]);
        song.overwrite_scene(c).expect("nothing queued");
        *song.live_mut_for_test() = was;
    }
    let song = p.orbit_mut();
    // Edits, so in slot 1 too (ADR 0083); the notes below are drift.
    let played = Chord::from_notes(&notes(&[60, 61, 62]));
    song.edit(&mut |s| {
        s.chords.played[1] = played;
        s.seed = 0xCAFE_F00D;
    });
    // Rings 1 and 2 with their own uneven steps, so no step can stand in
    // for another.
    for (r, base) in [(0, 36u8), (1, 60)] {
        for (i, n) in song.live_mut_for_test().rings[r]
            .ring
            .notes
            .iter_mut()
            .enumerate()
        {
            *n = Note::new(base + (i as u8 * 5 + r as u8) % 19).unwrap();
        }
    }
    song.bpm = Bpm::new(97).unwrap();
    song.queue(S[5]);
    p
}

/// `rich()` with nothing queued: `live` keeps its cluster.
fn fixture_project() -> Box<Project> {
    let mut p = rich();
    let current = p.orbit().current();
    p.orbit_mut().queue(current);
    p
}

/// `bytes` decoded over a fresh NEW, and whether the load was lossy.
fn loaded_lossy(bytes: &[u8]) -> (Box<Project>, bool) {
    let (mut q, _) = Project::boxed();
    let lossy = common::codec_util::decode_project_lossy(bytes, &mut q).expect("loads");
    (q, lossy)
}
