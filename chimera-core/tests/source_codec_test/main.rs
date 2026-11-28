// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Sources as card files and project records (ADR 0087, ADR 0093): the
//! `SourceHead`, the source CRC that names the file, `PoolSource` refs in a
//! project, and a load over the budget. 12-bit packing is `twelve_test`'s.

#[path = "../common/mod.rs"]
mod common;

use chimera_core::dsp::tape_engine::TapeEngineParams;
use chimera_core::dsp::tape_engine::read::{DESC_LEN, Descriptor, Shape};
use chimera_core::name::SoundName;
use chimera_core::project::Absence;
use chimera_core::project::arena::{ARENA_BYTES, Cost};
use chimera_core::project::test_support::{full_dense_slots, save_at};
use chimera_core::project::{
    LoadLink, PartId, Project, ProjectDecoder, ProjectNote, ProjectSource, ReplaceGuard, SlotId,
    SourceRef, load_project, project_file,
};
use chimera_core::source_table::AudioToken;
use chimera_core::storage::{
    Card, DecodeInPlace, Event, FileError, FileKind, Framer, Generation, Header, LoadError,
    ProjectId, ReadTag, RecordTag, RecordWriter, SaveError, Side, SourceHead, WholeShape, Wrote,
    read_source_into, source_crc, source_file, source_file_min_len, write_file, write_source,
};
use chimera_core::ui::view::SourceState;
use chimera_hal::store::{ByteSink, Dir, FileName, ReadSink, Store, StoreError, VolumeId};
use chimera_hal::testkit::MemStore;
use common::codec_util::{VecSink, decode_project, encode_project};
use core::ops::ControlFlow;

mod faults;
mod heads;
mod loads;
mod writes;
mod zones;

/// A Plain source of `frames` frames, its bytes a pattern of `seed`.
fn source(seed: u8, frames: u32, name: &str) -> (SourceHead, Vec<u8>) {
    let data: Vec<u8> = (0..3 * frames.div_ceil(2) as usize)
        .map(|i| (i as u32).wrapping_mul(37).wrapping_add(seed as u32) as u8)
        .collect();
    let head = SourceHead {
        sref: SourceRef {
            crc: source_crc(WholeShape::Plain, 1, &data),
            frames,
            rate: 24_000,
        },
        shape: Shape::Plain,
        count: 1,
        root: 6_000,
        period_q16: 0,
        name: SoundName::new(name).unwrap(),
    };
    (head, data)
}

/// What the arena holds for a source: its descriptor, then its bytes.
fn held(head: &SourceHead, data: &[u8]) -> Vec<u8> {
    let d = Descriptor::whole(head.shape, head.count, head.sref.rate).expect("a descriptor");
    let mut v = d.to_bytes().to_vec();
    v.extend_from_slice(data);
    v
}

/// Each record of a project file, in order: tag and payload.
fn records(bytes: &[u8]) -> Vec<(ReadTag, Vec<u8>)> {
    let mut f = Framer::new(bytes.len() as u32).unwrap();
    let mut v = Vec::new();
    f.push(bytes, &mut |e| {
        if let Event::Record(t, p) = e {
            v.push((t, p.to_vec()));
        }
        Ok(())
    })
    .unwrap();
    f.finish().unwrap();
    v
}

fn pool_sources(bytes: &[u8]) -> Vec<Vec<u8>> {
    records(bytes)
        .into_iter()
        .filter(|(t, _)| *t == ReadTag::Known(RecordTag::PoolSource))
        .map(|(_, p)| p)
        .collect()
}

fn sref(crc: u32, frames: u32) -> SourceRef {
    SourceRef {
        crc,
        frames,
        rate: 24_000,
    }
}

/// `p` saved as P0000001 on `s`, then loaded into a fresh project.
fn round_trip(s: &mut MemStore, p: &mut Project) -> (Box<Project>, Option<ProjectNote>) {
    let mut card = Card::new();
    assert!(matches!(save_at(&mut card, s, p, 1), ProjectNote::Saved(_)));
    let (mut q, t) = Project::boxed();
    let vol = s.mount().unwrap();
    let id = ProjectId::new(1).unwrap();
    let go = ReplaceGuard::check(&q, t, ProjectSource::File { id, vol }).expect("no prompt");
    let out = load_project(&mut card, s, &mut q, go, &LoadLink::new());
    assert!(out.swap.is_some(), "{:?}", out.note);
    (q, out.note)
}

/// Writes `(head, data)` as a source file on `s`.
fn put_source(s: &mut MemStore, head: &SourceHead, data: &[u8]) {
    let mut card = Card::new();
    let wrote = card
        .run(s, |s, r| write_source(s, r, head, data))
        .unwrap()
        .result
        .unwrap();
    assert_eq!(wrote, Wrote::New);
}

/// The bytes the audio reads for source `r`, if the arena holds them.
fn arena_bytes(p: &Project, tok: &mut AudioToken, r: SourceRef) -> Option<Vec<u8>> {
    let id = p.pool().find_source(r)?;
    tok.begin_block().bytes(id).map(<[u8]>::to_vec)
}

struct Bytes(Vec<u8>);

impl ReadSink for Bytes {
    fn begin(&mut self, _: u32) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    fn chunk(&mut self, b: &[u8]) -> ControlFlow<()> {
        self.0.extend_from_slice(b);
        ControlFlow::Continue(())
    }
}

/// `head` and `body` as a source file, framed whole: only the reader's own
/// checks stand between it and the arena.
fn put_raw(s: &mut MemStore, head: &SourceHead, body: &[u8]) {
    let vol = s.mount().unwrap();
    s.make_dir(vol, Dir::Chimera).unwrap();
    s.make_dir(vol, Dir::Tapes).unwrap();
    let h = Header {
        kind: FileKind::Source,
        generation: Generation::FIRST,
        name: None,
    };
    s.write(vol, source_file(head.sref), &mut |sink| {
        write_file(sink, &h, &mut |w| {
            w.put(RecordTag::SourceHead, &head.to_bytes())?;
            body.chunks(504)
                .try_for_each(|c| w.put(RecordTag::SourceData, c))
        })
    })
    .unwrap();
}

/// A store that garbles one byte of each source file it writes while
/// `garble`, and fails every source read with `Io` while `fail_reads`,
/// counting them.
struct Odd {
    inner: MemStore,
    garble: bool,
    fail_reads: bool,
    tape_reads: u32,
}

/// Flips the 600th byte put through it.
struct Garbled<'a> {
    inner: &'a mut dyn ByteSink,
    at: usize,
}

impl ByteSink for Garbled<'_> {
    fn put(&mut self, b: &[u8]) -> Result<(), StoreError> {
        let mut v = b.to_vec();
        if (0..v.len()).contains(&(600usize.wrapping_sub(self.at))) {
            v[600 - self.at] ^= 0x08;
        }
        self.at += b.len();
        self.inner.put(&v)
    }
}

impl Store for Odd {
    fn clear_read_fault(&mut self) {}
    fn mount(&mut self) -> Result<VolumeId, StoreError> {
        self.inner.mount()
    }
    fn list(
        &mut self,
        vol: VolumeId,
        dir: Dir,
        f: &mut dyn FnMut(FileName, u32),
    ) -> Result<(), StoreError> {
        self.inner.list(vol, dir, f)
    }
    fn read(
        &mut self,
        vol: VolumeId,
        file: FileName,
        sink: &mut dyn ReadSink,
    ) -> Result<(), StoreError> {
        if file.dir() == Dir::Tapes {
            self.tape_reads += 1;
            if self.fail_reads {
                return Err(StoreError::Io);
            }
        }
        self.inner.read(vol, file, sink)
    }
    fn write(
        &mut self,
        vol: VolumeId,
        file: FileName,
        body: &mut dyn FnMut(&mut dyn ByteSink) -> Result<(), StoreError>,
    ) -> Result<u32, StoreError> {
        if !(self.garble && file.dir() == Dir::Tapes) {
            return self.inner.write(vol, file, body);
        }
        self.inner
            .write(vol, file, &mut |w| body(&mut Garbled { inner: w, at: 0 }))
    }
    fn delete(&mut self, vol: VolumeId, file: FileName) -> Result<(), StoreError> {
        self.inner.delete(vol, file)
    }
    fn make_dir(&mut self, vol: VolumeId, dir: Dir) -> Result<(), StoreError> {
        self.inner.make_dir(vol, dir)
    }
    fn seal(&mut self, vol: VolumeId, file: FileName) -> Result<(), StoreError> {
        self.inner.seal(vol, file)
    }
}

fn odd() -> Odd {
    Odd {
        inner: MemStore::new(1),
        garble: false,
        fail_reads: false,
        tape_reads: 0,
    }
}

/// The CRC the pool once gave a zone set: `[ZoneSet, count]` and the
/// samples, no layout. `source_crc` no longer takes a `ZoneSet`.
fn layoutless_crc(count: u8, packed: &[u8]) -> u32 {
    let mut c = chimera_core::storage::Crc32::new();
    c.update(&[Shape::ZoneSet as u8, count]);
    c.update(packed);
    c.finish()
}

/// `h`'s samples as a 4-zone `ZoneSet` head, its CRC with no layout
/// folded in (`zone_set_crc` folds it).
fn zone_set(h: &SourceHead, data: &[u8]) -> SourceHead {
    SourceHead {
        shape: Shape::ZoneSet,
        count: 4,
        sref: SourceRef {
            crc: layoutless_crc(4, data),
            ..h.sref
        },
        ..*h
    }
}
