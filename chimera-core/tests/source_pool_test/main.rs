// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Sources in the pool (ADR 0087): their table, the gate a compaction
//! closes, retirement, purge, NEW, and pass 1 against the whole arena.

#[path = "../common/mod.rs"]
mod common;

use std::collections::BTreeMap;

use chimera_core::name::SoundName;
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;
use chimera_core::project::arena::{ARENA_BYTES, Cost};
use chimera_core::project::test_support::{
    FlipOnSecondRead, full_dense_slots, save_at, save_part_to,
};
use chimera_core::project::{
    EncodedSound, LoadLink, PartFrom, PartId, PartSource, Project, ProjectNote, ProjectSource,
    ProjectStatus, Purged, ReplaceGuard, SlotId, SourceId, SourceRef, Subject, TemplateCrc,
    boot_project, load_project, project_file, project_status, source_users,
};
use chimera_core::source_table::{Answer, AudioToken, GateView, SourceTable};
use chimera_core::storage::{Card, FileError, ProjectId, Side};
use chimera_core::ui::browser;
use chimera_hal::store::{Dir, Store};
use chimera_hal::testkit::MemStore;
use common::codec_util::encode_project;

mod gate;
mod loads;
mod model;
mod new_project;
mod pins;
mod refs;
mod sweep;
mod table;

/// CHOIR: 27 900 frames at 24 kHz, 41 850 B held, 41K on the meter.
const CHOIR: SourceRef = SourceRef {
    crc: 0xC401_0001,
    frames: 27_900,
    rate: 24_000,
};

fn sref(crc: u32, frames: u32) -> SourceRef {
    SourceRef {
        crc,
        frames,
        rate: 24_000,
    }
}

/// `r`'s 12-bit pairs, a pattern of its own.
fn audio(r: SourceRef) -> Vec<u8> {
    let len = 3 * r.frames.div_ceil(2) as usize;
    (0..len)
        .map(|i| (i as u32).wrapping_mul(31).wrapping_add(r.crc) as u8)
        .collect()
}

fn store(p: &mut Project, r: SourceRef) -> SourceId {
    p.source_store(r, &audio(r)).expect("fits")
}

/// A Sound named `name` on source `r`, in the first free slot.
fn tape_sound(p: &mut Project, name: &str, r: SourceRef) -> SlotId {
    let s = p.pool().first_free().expect("a free slot");
    let mut x = Sound::init(EngineType::Algo);
    x.name = SoundName::new(name).unwrap();
    x.source = Some(r.into());
    p.pool_store(s, &x).unwrap();
    s
}

fn load(p: &mut Project, t: TemplateCrc, part: PartId, s: SlotId) {
    let src = PartSource {
        part,
        from: PartFrom::Slot(s),
    };
    let c = ReplaceGuard::check(p, t, src).expect("a Clean Part");
    p.replace_part(c).unwrap();
}

fn pending(p: &Project) -> Cost {
    p.pool().split().2
}

/// UI passes with no audio reader: a gate is answered at once.
fn quiet(p: &mut Project) {
    for _ in 0..3 {
        p.sources_pass();
    }
}

const BLOCK: usize = 64;

/// A stub TAPE voice: latched to a source at note-on, it plays its bytes
/// a block at a time through the view. It waits while the gate moves its
/// source, and ends when its row is gone.
struct Voice {
    id: SourceId,
    pos: usize,
    len: usize,
    out: Vec<u8>,
    /// The blocks it played in, and those it waited at the gate.
    played: Vec<usize>,
    held: usize,
    gone: bool,
}

impl Voice {
    fn on(id: SourceId, len: usize) -> Voice {
        Voice {
            id,
            pos: 0,
            len,
            out: Vec::new(),
            played: Vec::new(),
            held: 0,
            gone: false,
        }
    }

    fn ended(&self) -> bool {
        self.pos == self.len || self.gone
    }

    fn block(&mut self, v: &GateView<'_>, n: usize) {
        if self.ended() {
            return;
        }
        match v.bytes(self.id) {
            Some(b) => {
                let end = (self.pos + BLOCK).min(self.len);
                self.out.extend_from_slice(&b[self.pos..end]);
                self.pos = end;
                self.played.push(n);
            }
            None if v.moving(self.id) => self.held += 1,
            None => self.gone = true,
        }
    }

    /// Latched and not ended, waiting at the gate included.
    fn sounding(&self) -> u32 {
        if self.ended() { 0 } else { self.id.bit() }
    }
}

/// The audio side: the table's one reader, its voices, and note-ons
/// that land at the next block.
struct Audio {
    tok: AudioToken,
    voices: Vec<Voice>,
    queued: Vec<Voice>,
    n: usize,
}

impl Audio {
    fn of(p: &Project) -> Audio {
        Audio {
            tok: p.pool().table().reader().expect("one reader"),
            voices: Vec::new(),
            queued: Vec::new(),
            n: 0,
        }
    }

    fn note_on(&mut self, id: SourceId, len: usize) {
        self.queued.push(Voice::on(id, len));
    }

    fn block(&mut self) {
        {
            let v = self.tok.begin_block();
            self.voices.append(&mut self.queued);
            for voice in &mut self.voices {
                voice.block(&v, self.n);
            }
        }
        let mask = self.sounding();
        self.tok.store_sounding(mask);
        self.n += 1;
    }

    fn blocks(&mut self, n: usize) {
        for _ in 0..n {
            self.block();
        }
    }

    fn sounding(&self) -> u32 {
        self.voices.iter().fold(0, |m, x| m | x.sounding())
    }
}

/// One UI pass while the audio runs: each wait for its answer is one
/// block, two at most. The blocks it ran.
fn pass(p: &mut Project, a: &mut Audio) -> usize {
    let mut k = 0;
    p.sources_pass_with(|| {
        a.block();
        k += 1;
        k < 3
    });
    k
}

/// NEW, confirmed: a pool holding sources is a project with changes.
fn new_go(q: &Project, t: TemplateCrc) -> chimera_core::project::Confirmed<ProjectSource> {
    ReplaceGuard::check(q, t, ProjectSource::New).unwrap_or_else(|n| n.into_pending().anyway(q))
}
