// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The console's `put` and `ls` on a FAT card in RAM, through `answer` as
//! the shells drive them: a project file saved the unit's way, every
//! failure leaving the pair loading as before, with no cluster lost.

#[path = "../common/console.rs"]
mod console;
#[path = "../common/image.rs"]
mod image;
#[path = "../common/probe.rs"]
mod probe;
#[path = "../common/tools.rs"]
mod tools;
#[path = "../common/tree.rs"]
mod tree;

use chimera_core::console::{
    PUT_CHUNK_BYTES, PUT_DEADLINE_MS, PUT_MAX_BYTES, PutArg, PutTo, find_staged, put,
};
use chimera_core::dsp::tape_engine::read::DESC_LEN;
use chimera_core::factory;
use chimera_core::name::{Name, SoundName};
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;
use chimera_core::project::test_support::full_dense;
use chimera_core::project::{
    Project, ProjectDecoder, encode_new_project, encode_project, list_projects, project_file,
};
use chimera_core::storage::{
    BuildStamp, Card, FileKind, Generation, Header, LibId, LibraryDecoder, ProjectId, RecordWriter,
    Side, SourceHead, encode_library_sound, library_file, load_ab_in_place, peek_header,
    read_source_into, source_name, write_file,
};
use chimera_fat::FatStore;
use chimera_hal::store::{Dir, FileName, Store, StoreError, VolumeId};
use console::*;
use image::{Cut, CutDisk, RamDisk, fat_check, fat16, with_clusters};
use probe::{Probed, Sink, log, probed, swept_clean};
use std::rc::Rc;

mod bank2_puts;
mod bank2_reads;
mod faults;
mod gets;
mod puts;
mod refusals;
mod sounds;
mod sources;

const ID: u32 = 14;
const PATH: &str = "/CHIMERA/PROJECTS/P0000014.A";

fn put_line(path: &str, body: &[u8]) -> String {
    format!("put {path} {} {:08x}\n", body.len(), crc(body))
}

/// A whole project file, NEW's records, named `name`, at generation `g`.
fn project_bytes(name: &str, g: u32) -> Vec<u8> {
    file_of(name, g, &mut |w| encode_new_project(w))
}

/// A project with a full, dense pool: about 60 KB.
fn big_project_bytes(name: &str, g: u32) -> Vec<u8> {
    let (p, _) = full_dense();
    file_of(name, g, &mut |w| encode_project(&p, w))
}

fn file_of(
    name: &str,
    g: u32,
    body: &mut dyn FnMut(&mut RecordWriter<'_>) -> Result<(), StoreError>,
) -> Vec<u8> {
    let h = Header {
        kind: FileKind::Project,
        generation: Generation::new(g),
        name: Some(Name::new(name).unwrap()),
    };
    let mut out = Bytes(Vec::new());
    write_file(&mut out, &h, body).unwrap();
    out.0
}

fn side(s: Side) -> FileName {
    project_file(ProjectId::new(ID).unwrap()).side(s)
}

/// A FAT16 card with `/CHIMERA` and its id.
fn card<S: Store>(s: &mut S) -> VolumeId {
    let vol = s.mount().unwrap();
    s.make_dir(vol, Dir::Chimera).unwrap();
    vol
}

fn read<S: Store>(s: &mut S, vol: VolumeId, f: FileName) -> Option<Vec<u8>> {
    let mut sink = Sink::default();
    s.read(vol, f, &mut sink).ok().map(|()| sink.0)
}

/// The project a load takes: its name and generation.
fn loads<S: Store>(s: &mut S) -> Option<(String, Generation)> {
    let (mut p, _) = Project::boxed();
    let h = Card::new()
        .run(s, |s, r| {
            load_ab_in_place(
                s,
                r,
                project_file(ProjectId::new(ID).unwrap()),
                &mut ProjectDecoder::new_for_test(&mut p),
            )
        })
        .ok()?
        .result
        .ok()?;
    Some((h.name.unwrap().as_str().to_owned(), h.generation))
}

/// A card holding the pair at generations 5 (A) and 6 (B), named OLD.
fn old_pair<S: Store>(s: &mut S) -> VolumeId {
    let vol = card(s);
    s.make_dir(vol, Dir::Projects).unwrap();
    for (sd, g) in [(Side::A, 5), (Side::B, 6)] {
        let b = project_bytes("OLD", g);
        s.write(vol, side(sd), &mut |w| w.put(&b)).unwrap();
    }
    vol
}

/// Nothing cross-linked, no file over its chain, no cluster lost.
fn clean(disk: &RamDisk) {
    let r = fat_check(disk);
    assert!(
        r.cross_linked.is_empty(),
        "cross-linked {:?}",
        r.cross_linked
    );
    assert!(r.short.is_empty(), "over their chains {:?}", r.short);
    assert!(r.lost.is_empty(), "lost {:?}", r.lost);
}

// Device errors and power cuts, at every block a put writes.

/// A card holding the old pair, as a `CutDisk` slot.
fn cut_base() -> RamDisk {
    let mut s = FatStore::new(with_clusters(4_200, 0xC0DE));
    old_pair(&mut s);
    let RamDisk(blocks) = s.device();
    RamDisk(blocks.clone())
}

fn copy(d: &RamDisk) -> RamDisk {
    RamDisk(d.0.clone())
}

// Library Sounds: `ls sounds`, `put`, `rm` and `get` in `/CHIMERA/SOUNDS`.

const STAMP: BuildStamp = BuildStamp::new("0.1.0", "02e440e2", false);

/// Factory Sound `i`, named as its library file's header names it.
fn sound_of(i: usize) -> Sound {
    let mut s = factory::factory_sound(i).unwrap();
    s.name = SoundName::new("LIB").unwrap();
    s
}

/// Sound `i` as a library file at generation `g`.
fn sound_bytes(i: usize, g: u32) -> Vec<u8> {
    let s = sound_of(i);
    let h = Header {
        kind: FileKind::Sound,
        generation: Generation::new(g),
        name: Some(Name::new("LIB").unwrap()),
    };
    let mut out = Bytes(Vec::new());
    write_file(&mut out, &h, &mut |w| {
        encode_library_sound(&s, &STAMP, None, w)
    })
    .unwrap();
    out.0
}

fn sound_name(stem: &str) -> FileName {
    let (stem, ext) = stem.split_once('.').unwrap_or((stem, ""));
    FileName::new(Dir::Sounds, stem.as_bytes(), ext.as_bytes()).unwrap()
}

/// A card with S0000001 (Sound 0, A at 1), S0000002 (Sound 1, A at 1 and
/// B at 2) and the factory S9000001 (Sound 2).
fn library<S: Store>(s: &mut S) -> VolumeId {
    let vol = card(s);
    s.make_dir(vol, Dir::Sounds).unwrap();
    for (name, i, g) in [
        ("S0000001.A", 0, 1),
        ("S0000002.A", 1, 1),
        ("S0000002.B", 1, 2),
        ("S9000001.A", 2, 1),
    ] {
        let b = sound_bytes(i, g);
        s.write(vol, sound_name(name), &mut |w| w.put(&b)).unwrap();
    }
    vol
}

fn on_card<S: Store>(s: &mut S, name: &str) -> Option<Vec<u8>> {
    let vol = s.mount().unwrap();
    read(s, vol, sound_name(name))
}

fn overwrite<S: Store>(s: &mut S, name: &str, b: &[u8]) {
    let vol = s.mount().unwrap();
    s.write(vol, sound_name(name), &mut |w| w.put(b)).unwrap();
}

fn body(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(13) ^ 0x5A).collect()
}
