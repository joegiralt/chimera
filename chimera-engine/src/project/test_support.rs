// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Project fixtures for tests: a project that fills every record kind, a
//! comparison that says what differs, stores that fail on cue, and the
//! card suite every `Store` passes.

use alloc::boxed::Box;
use alloc::format;
use alloc::vec::Vec;
use core::ops::ControlFlow;

use chimera_hal::store::{ByteSink, CHUNK, Dir, FileName, ReadSink, Store, StoreError, VolumeId};

use crate::storage::{
    Card, CardEvent, FileError, FileKind, Generation, Header, ProjectId, Side, write_file,
};

use crate::addr::{BlockRef, Blocks, ParamAddr};
use crate::block::{Block, ParamKind};
use crate::factory::{FACTORY_LEN, factory_sound};
use crate::mod_path::LABEL_LEN;
use crate::modulation::{MAX_MOD_SOURCES, ModState};
use crate::name::{ProjectName, SoundName};
use crate::params::{EngineType, FilterParams, OutParams};
use crate::part::PartParams;
use crate::preset::Sound;

use super::{
    Confirmed, DeleteTarget, FreshFile, Line, LoadLink, LoadOutcome, Origin, OverwriteTarget,
    PartFrom, PartId, PartSet, PartSource, Project, ProjectEntry, ProjectFile, ProjectNote,
    ProjectSource, ProjectStatus, ReplaceGuard, SaveTo, SlotId, Subject, TemplateCrc,
    clear_project, delete_project, list_projects, load_project, new_project_id, part_status,
    project_crc, project_file, project_status, save_project,
};

/// `Project::save_part_to`, which only a Part action reaches outside tests.
pub fn save_part_to(p: &mut Project, part: PartId, s: SlotId) -> PartSet {
    p.save_part_to(part, s).expect("the pool has room")
}

/// Where a test saves `p` as `f`: SAVE when it is `p`'s own file, else a
/// fresh file (refused if a pair is there).
pub fn save_to(p: &Project, f: ProjectFile) -> SaveTo {
    if p.meta().file() == Some(f) {
        SaveTo::Own
    } else {
        SaveTo::Fresh(FreshFile::for_test(f))
    }
}

/// DELETE answered on `f` as its card lists it now.
pub fn confirm_delete_of<S: Store>(s: &mut S, f: ProjectFile) -> Confirmed<DeleteTarget> {
    let all = listed(&mut Card::new(), s);
    confirm_delete(all.iter().find(|e| e.file() == f).expect("listed"))
}

/// SAVE OVER or CLEAR answered on `e`, as the SETTINGS prompt answers it.
pub fn confirm_overwrite(e: &ProjectEntry) -> Confirmed<OverwriteTarget> {
    Confirmed::<OverwriteTarget>::unasked(e)
}

/// DELETE answered on `e`.
pub fn confirm_delete(e: &ProjectEntry) -> Confirmed<DeleteTarget> {
    Confirmed::<DeleteTarget>::unasked(e)
}

/// NEW with all 128 slots filled: the factory Sounds and INIT, then edited
/// and renamed copies of them. Parts from slots 0, 3 and 9 and from INIT;
/// two Parts edited after loading, one of them renamed; non-default FX and
/// mix; the name `FULL`.
pub fn full() -> (Box<Project>, TemplateCrc) {
    let (mut p, t) = Project::boxed();
    for s in SlotId::ALL
        .into_iter()
        .skip(FACTORY_LEN + EngineType::PLAYABLE.len())
    {
        let i = s.index();
        let mut sound = match i % 3 {
            0 => Sound::init(EngineType::Modal),
            _ => factory_sound(i % FACTORY_LEN).expect("a factory Sound"),
        };
        sound.name = SoundName::new(&format!("COPY {i:02}")).expect("a valid name");
        sound
            .params
            .filter
            .set(FilterParams::CUTOFF, 200.0 + 100.0 * i as f32);
        sound.params.out.set(OutParams::VOLUME, i as f32 / 40.0);
        p.pool_store(s, &sound).expect("128 sparse Sounds fit");
    }
    let loads = [
        (0, PartFrom::Slot(SlotId::ALL[0])),
        (1, PartFrom::Slot(SlotId::ALL[3])),
        (2, PartFrom::Slot(SlotId::ALL[9])),
        (3, PartFrom::Init(EngineType::Modal)),
        (5, PartFrom::Slot(SlotId::ALL[3])),
    ];
    for (part, from) in loads {
        let src = PartSource {
            part: PartId::ALL[part],
            from,
        };
        let c = ReplaceGuard::check(&p, t, src).expect("a Clean Part");
        p.replace_part(c).expect("a filled slot");
    }
    let e = p.edit_part(PartId::ALL[1]);
    e.sound.params.filter.set(FilterParams::RESONANCE, 0.6);
    e.sound.params.out.set(OutParams::SEND2, 0.4);
    e.sound.name = SoundName::new("RENAMED").expect("a valid name");
    p.edit_part(PartId::ALL[3])
        .sound
        .params
        .out
        .set(OutParams::VOLUME, 0.25);
    let mix = p.edit_part(PartId::ALL[2]).mix;
    mix.set(PartParams::PAN, -0.5);
    mix.set(PartParams::LEVEL, 0.6);
    // Its EQ (ADR 0284).
    mix.set(PartParams::TILT, -21.0);
    mix.set(PartParams::LO_CUT, 1.0);
    // Its SMART EQ role, and the master's SMART EQ (ADR 0296).
    mix.set(PartParams::ROLE, 0.0);
    let fx = p.edit_fx();
    fx.comp.set(crate::dsp::comp::CompParams::SMART_EQ, 1.0);
    fx.comp.set(crate::dsp::comp::CompParams::AMOUNT, 100.0);
    fx.delay.mix = 0.3;
    fx.reverb.mix = 0.45;
    fx.chorus.mode = 2;
    // Part 5's kit: a pad's every field (ADR 0265).
    let pad = p
        .kit_mut(PartId::ALL[4])
        .pad_mut(crate::dsp::drum::types::PadId::ALL[6]);
    pad.set_machine(crate::dsp::drum::types::Machine::MetalJingle.into());
    pad.set_pan(crate::dsp::drum::types::Pan::clamped(-20));
    pad.set_choke(crate::dsp::drum::types::ChokeGroup::A);
    pad.set_retrig(crate::dsp::tape_engine::params::Retrig::Stack);
    // Its sound (ADR 0269).
    pad.sound_mut()
        .filter_mut()
        .set_kind(crate::dsp::filter::FilterKind::Ladder);
    p.set_name(ProjectName::new("FULL").expect("a valid name"));
    (p, t)
}

/// Every stored param of `s` drawn by `seed` (a real from its range, an
/// enum from codes 0..8), a full registry and every route: larger than a
/// Sound was before sparse encoding (ADR 0087), so a card test still writes
/// a chain of many clusters.
pub fn dense(s: &mut Sound, seed: u64) {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for b in BlockRef::ALL {
        let mut blk = s.params.block_mut(b);
        for sp in b.specs().iter().filter(|sp| sp.stored) {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            // Another engine's block is not the Sound's (ADR 0413): its
            // draws are taken all the same, so the rest land as they did.
            let Some(blk) = blk.as_mut() else {
                continue;
            };
            if sp.kind == ParamKind::Enum {
                // A code this param takes now; a refused one writes nothing.
                let _ = blk.set_enum_code(sp.id, (x >> 56) as u8 % 8);
            } else {
                let u = (x >> 40) as f32 / (1 << 24) as f32;
                blk.set(sp.id, sp.min + u * (sp.max - sp.min));
            }
        }
    }
    // A full registry and every route.
    let addrs = BlockRef::ALL
        .into_iter()
        .flat_map(|b| b.specs().iter().map(move |sp| ParamAddr::new(b, sp.id)))
        .filter(|a| a.modulatable());
    for (i, a) in addrs.enumerate() {
        // Full, or already in: skipped.
        let _ = s.dest_registry.add(a, [b'A' + (i % 26) as u8; LABEL_LEN]);
    }
    s.mod_state = ModState::from_registry(&s.dest_registry, MAX_MOD_SOURCES);
    for src in 0..s.mod_state.num_sources() {
        for d in 0..s.mod_state.num_dests() {
            s.mod_state
                .set_route(src, d, (seed as usize + src + d) as i8);
        }
    }
}

/// `full()` with every Part and each of the first 32 slots no Part came
/// from `dense` (a Part's Origin keeps its slot's CRC): about 60 KB on the
/// card, as the 32-slot pool's was.
pub fn full_dense() -> (Box<Project>, TemplateCrc) {
    full_dense_slots(32)
}

/// `full_dense` over the first `n` slots, as far as the arena has room;
/// past it a slot stays sparse. All 128: about 175 KB on the card.
pub fn full_dense_slots(n: usize) -> (Box<Project>, TemplateCrc) {
    let (mut p, t) = full();
    for s in SlotId::ALL.into_iter().take(n) {
        if let Some(mut x) = p
            .pool()
            .get(s)
            .filter(|_| p.users(s).is_empty())
            .map(|e| e.to_sound())
        {
            dense(&mut x, s.index() as u64);
            // Past the arena's room the slot stays sparse.
            let _ = p.pool_store(s, &x);
        }
    }
    for (i, id) in PartId::ALL.into_iter().enumerate() {
        dense(p.edit_part(id).sound, 100 + i as u64);
    }
    (p, t)
}

/// Panics with the first difference: the names, each slot (its bytes),
/// each Part's Sound (`bits_eq`), mix, kit, Origin (slot and CRC, or engine;
/// never the generation) and `part_status`, the FX, ORBIT, then
/// `project_crc`.
pub fn same(a: &Project, b: &Project) {
    assert_eq!(a.meta().name(), b.meta().name(), "project name");
    for s in SlotId::ALL {
        match (a.pool().get(s), b.pool().get(s)) {
            (None, None) => {}
            (Some(x), Some(y)) => assert!(
                x == y,
                "slot {}: {} vs {}",
                s.index(),
                x.name().as_str(),
                y.name().as_str()
            ),
            (x, y) => panic!(
                "slot {}: filled {} vs {}",
                s.index(),
                x.is_some(),
                y.is_some()
            ),
        }
    }
    for id in PartId::ALL {
        let (x, y) = (a.part(id), b.part(id));
        let n = id.index();
        assert!(x.sound.bits_eq(&y.sound), "Part {n} sound");
        assert_eq!(x.mix, y.mix, "Part {n} mix");
        assert_eq!(a.kit(id), b.kit(id), "Part {n} kit");
        match (x.origin(), y.origin()) {
            (
                Origin::Slot {
                    slot: s1, crc: c1, ..
                },
                Origin::Slot {
                    slot: s2, crc: c2, ..
                },
            ) => assert_eq!((s1, c1), (s2, c2), "Part {n} origin"),
            (o1, o2) => assert_eq!(o1, o2, "Part {n} origin"),
        }
        let id = PartId::ALL[n];
        assert_eq!(part_status(a, id), part_status(b, id), "Part {n} status");
    }
    assert_eq!(a.perf().fx, b.perf().fx, "FX");
    assert_eq!(a.orbit(), b.orbit(), "ORBIT");
    assert_eq!(project_crc(a), project_crc(b), "project_crc");
}

/// A store whose writes, while `.1`, put half the body, then fail `Full`.
pub struct FullOnWrite<S>(pub S, pub bool);

/// Counts a body's bytes, keeping none.
struct Count(usize);

impl ByteSink for Count {
    fn put(&mut self, b: &[u8]) -> Result<(), StoreError> {
        self.0 += b.len();
        Ok(())
    }
}

/// Passes `left` bytes on, then fails `Full`.
struct Half<'a> {
    inner: &'a mut dyn ByteSink,
    left: usize,
}

impl ByteSink for Half<'_> {
    fn put(&mut self, b: &[u8]) -> Result<(), StoreError> {
        let n = b.len().min(self.left);
        self.inner.put(&b[..n])?;
        self.left -= n;
        if n < b.len() {
            return Err(StoreError::Full);
        }
        Ok(())
    }
}

impl<S: Store> Store for FullOnWrite<S> {
    fn read_fault(&self) -> chimera_hal::card_bus::CardFault {
        self.0.read_fault()
    }
    fn clear_read_fault(&mut self) {
        self.0.clear_read_fault()
    }
    fn mount(&mut self) -> Result<VolumeId, StoreError> {
        self.0.mount()
    }

    fn list(
        &mut self,
        vol: VolumeId,
        dir: Dir,
        f: &mut dyn FnMut(FileName, u32),
    ) -> Result<(), StoreError> {
        self.0.list(vol, dir, f)
    }

    fn read(
        &mut self,
        vol: VolumeId,
        file: FileName,
        sink: &mut dyn ReadSink,
    ) -> Result<(), StoreError> {
        self.0.read(vol, file, sink)
    }

    fn write(
        &mut self,
        vol: VolumeId,
        file: FileName,
        body: &mut dyn FnMut(&mut dyn ByteSink) -> Result<(), StoreError>,
    ) -> Result<u32, StoreError> {
        if !self.1 {
            return self.0.write(vol, file, body);
        }
        let mut count = Count(0);
        body(&mut count)?;
        let left = count.0 / 2;
        self.0.write(vol, file, &mut |w| {
            body(&mut Half { inner: w, left })?;
            Err(StoreError::Full)
        })
    }

    fn delete(&mut self, vol: VolumeId, file: FileName) -> Result<(), StoreError> {
        self.0.delete(vol, file)
    }

    fn make_dir(&mut self, vol: VolumeId, dir: Dir) -> Result<(), StoreError> {
        self.0.make_dir(vol, dir)
    }

    fn seal(&mut self, vol: VolumeId, file: FileName) -> Result<(), StoreError> {
        self.0.seal(vol, file)
    }
}

/// A store that flips one byte, mid-file, of `file` from its second read
/// on: the card changed between a load's two passes.
pub struct FlipOnSecondRead<S> {
    pub inner: S,
    pub file: FileName,
    reads: u8,
}

impl<S> FlipOnSecondRead<S> {
    pub fn new(inner: S, file: FileName) -> Self {
        FlipOnSecondRead {
            inner,
            file,
            reads: 0,
        }
    }

    /// Reads of `file` so far.
    pub fn reads(&self) -> u8 {
        self.reads
    }
}

/// Flips the byte at `at`.
struct Flip<'a> {
    inner: &'a mut dyn ReadSink,
    at: usize,
    pos: usize,
}

impl ReadSink for Flip<'_> {
    fn begin(&mut self, len: u32) -> ControlFlow<()> {
        self.at = len as usize / 2;
        self.inner.begin(len)
    }

    fn chunk(&mut self, bytes: &[u8]) -> ControlFlow<()> {
        let (start, end) = (self.pos, self.pos + bytes.len());
        self.pos = end;
        if !(start..end).contains(&self.at) {
            return self.inner.chunk(bytes);
        }
        let mut c = [0; CHUNK];
        c[..bytes.len()].copy_from_slice(bytes);
        c[self.at - start] ^= 0x10;
        self.inner.chunk(&c[..bytes.len()])
    }
}

impl<S: Store> Store for FlipOnSecondRead<S> {
    fn read_fault(&self) -> chimera_hal::card_bus::CardFault {
        self.inner.read_fault()
    }
    fn clear_read_fault(&mut self) {
        self.inner.clear_read_fault()
    }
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
        if file != self.file {
            return self.inner.read(vol, file, sink);
        }
        self.reads = self.reads.saturating_add(1);
        if self.reads < 2 {
            return self.inner.read(vol, file, sink);
        }
        let mut flip = Flip {
            inner: sink,
            at: 0,
            pos: 0,
        };
        self.inner.read(vol, file, &mut flip)
    }

    fn write(
        &mut self,
        vol: VolumeId,
        file: FileName,
        body: &mut dyn FnMut(&mut dyn ByteSink) -> Result<(), StoreError>,
    ) -> Result<u32, StoreError> {
        self.inner.write(vol, file, body)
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

/// A store whose second read of `file` on fails with `err` before any
/// byte: the card pulled (`NoCard`) or swapped (`VolumeChanged`) between
/// a load's two passes.
pub struct FailOnSecondRead<S> {
    pub inner: S,
    pub file: FileName,
    pub err: StoreError,
    reads: u8,
}

impl<S> FailOnSecondRead<S> {
    pub fn new(inner: S, file: FileName, err: StoreError) -> Self {
        FailOnSecondRead {
            inner,
            file,
            err,
            reads: 0,
        }
    }

    /// Reads of `file` so far.
    pub fn reads(&self) -> u8 {
        self.reads
    }
}

impl<S: Store> Store for FailOnSecondRead<S> {
    fn read_fault(&self) -> chimera_hal::card_bus::CardFault {
        self.inner.read_fault()
    }
    fn clear_read_fault(&mut self) {
        self.inner.clear_read_fault()
    }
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
        if file == self.file {
            self.reads = self.reads.saturating_add(1);
            if self.reads >= 2 {
                return Err(self.err);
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
        self.inner.write(vol, file, body)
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

fn pid(n: u32) -> ProjectId {
    ProjectId::new(n).expect("an id")
}

/// `P000000n` on the card in the slot.
fn at<S: Store>(s: &mut S, n: u32) -> ProjectFile {
    ProjectFile::new(pid(n), s.mount().expect("a card"))
}

/// `p` saved as `P000000n` on the card in the slot: over its own file,
/// over that file as listed (confirmed), or to it fresh.
pub fn save_at<S: Store>(card: &mut Card, s: &mut S, p: &mut Project, n: u32) -> ProjectNote {
    let f = at(s, n);
    let to = if p.meta().file() == Some(f) {
        SaveTo::Own
    } else {
        match listed(card, s).iter().find(|e| e.id == f.id()) {
            Some(e) => SaveTo::Over(confirm_overwrite(e)),
            None => SaveTo::Fresh(FreshFile::for_test(f)),
        }
    };
    save_project(card, s, p, to).out
}

fn entry_of<S: Store>(card: &mut Card, s: &mut S, n: u32) -> ProjectEntry {
    let found = listed(card, s).into_iter().find(|e| e.id == pid(n));
    found.expect("listed")
}

/// Every entry `list_projects` gives, and its note.
fn listed<S: Store>(card: &mut Card, s: &mut S) -> Vec<ProjectEntry> {
    let mut v = Vec::new();
    let out = list_projects(card, s, &mut |e| v.push(e));
    assert_eq!(out.note, None, "list");
    assert!(out.event.is_some());
    v
}

fn saved(note: ProjectNote) {
    assert!(matches!(note, ProjectNote::Saved(_)), "{note:?}");
}

/// A file listed on this card, confirmed (no prompt) and loaded into `q`.
fn load_listed<S: Store>(
    card: &mut Card,
    s: &mut S,
    q: &mut Project,
    t: TemplateCrc,
    id: ProjectId,
    link: &LoadLink,
) -> LoadOutcome {
    let vol = listed(card, s)
        .iter()
        .find(|e| e.id == id)
        .map_or_else(|| s.mount().expect("a card"), |e| e.vol);
    let go = ReplaceGuard::check(q, t, ProjectSource::File { id, vol }).expect("no prompt");
    load_project(card, s, q, go, link)
}

/// Both sides of `id`'s pair cut short: listed with an error.
pub fn damage<S: Store>(card: &mut Card, s: &mut S, id: ProjectId) {
    for side in [Side::A, Side::B] {
        put_side(card, s, id, side, b"junk");
    }
}

/// Raw bytes as one side of `id`'s pair.
fn put_side<S: Store>(card: &mut Card, s: &mut S, id: ProjectId, side: Side, bytes: &[u8]) {
    let out = card.run(s, |s, r| {
        s.make_dir(r.volume(), Dir::Chimera)?;
        s.make_dir(r.volume(), Dir::Projects)?;
        s.write(r.volume(), project_file(id).side(side), &mut |w| {
            w.put(bytes)
        })
    });
    out.and_then(|o| o.result).expect("a raw write");
}

/// A header-only file of `kind`, its version and name as given.
fn header_bytes(kind: FileKind, generation: u32, name: &str) -> Vec<u8> {
    struct V(Vec<u8>);
    impl ByteSink for V {
        fn put(&mut self, b: &[u8]) -> Result<(), StoreError> {
            self.0.extend_from_slice(b);
            Ok(())
        }
    }
    let h = Header {
        kind,
        generation: Generation::new(generation),
        name: Some(ProjectName::new(name).expect("a name")),
    };
    let mut v = V(Vec::new());
    write_file(&mut v, &h, &mut |_| Ok(())).expect("a file");
    v.0
}

/// The first id a new project takes, above the demos.
const FIRST: u32 = super::PROJECT_DEMO_TOP + 1;

/// The save, load, list and delete cases every `Store` passes (a
/// `MemStore`, the desktop's `DirStore`): each on a fresh store.
pub fn project_store_suite<S: Store>(make: &mut dyn FnMut() -> S) {
    save_then_load_is_bit_identical(&mut make());
    first_save_makes_the_dirs(make);
    list_and_next_id(&mut make());
    delete_rules(&mut make());
    confirmed_writes_refuse_a_moved_file(&mut make());
    fresh_file_taken_since_is_refused(&mut make());
    missing_file(&mut make());
}

fn save_then_load_is_bit_identical<S: Store>(store: &mut S) {
    let mut card = Card::new();
    let (mut p, _) = full();
    let fresh = new_project_id(&mut card, store).out.expect("an id");
    let file = fresh.file();
    let id = file.id();
    assert_eq!(file, at(store, FIRST));
    saved(save_project(&mut card, store, &mut p, SaveTo::Fresh(fresh)).out);
    assert_eq!(p.meta().file(), Some(file));
    assert_eq!(p.meta().id(), Some(id));
    let (mut q, t) = Project::boxed();
    let link = LoadLink::new();
    let out = load_listed(&mut card, store, &mut q, t, id, &link);
    assert!(out.swap.is_some() && out.note.is_none(), "{:?}", out.note);
    assert_eq!(out.event, Some(CardEvent::Same));
    assert_eq!(link.epoch(), 1);
    same(&p, &q);
    assert_eq!(project_status(&q, t), ProjectStatus::Saved);
    assert_eq!(q.meta().id(), Some(id));
}

fn first_save_makes_the_dirs<S: Store>(make: &mut dyn FnMut() -> S) {
    // A bare card, and one with /CHIMERA only.
    for chimera in [false, true] {
        let mut s = make();
        let mut card = Card::new();
        if chimera {
            let out = card.run(&mut s, |s, r| s.make_dir(r.volume(), Dir::Chimera));
            out.and_then(|o| o.result).expect("/CHIMERA");
        }
        assert_eq!(
            new_project_id(&mut card, &mut s).out.map(|f| f.file()),
            Ok(at(&mut s, FIRST)),
            "no PROJECTS"
        );
        assert!(listed(&mut card, &mut s).is_empty());
        let (mut p, _) = Project::boxed();
        saved(save_at(&mut card, &mut s, &mut p, 1));
        let got = listed(&mut card, &mut s);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, Some(p.meta().name()));
    }
}

fn list_and_next_id<S: Store>(s: &mut S) {
    let mut card = Card::new();
    let vol = s.mount().expect("a card");
    let named = |n: &str| {
        let (mut p, _) = Project::boxed();
        p.set_name(ProjectName::new(n).expect("a name"));
        p
    };
    for (n, name) in [(1, "ONE"), (2, "TWO"), (5, "FIVE")] {
        // The demos' ids below FIRST never move the next one.
        assert_eq!(
            new_project_id(&mut card, s)
                .out
                .expect("an id")
                .file()
                .id()
                .get(),
            FIRST
        );
        // Each fresh pair from 1, as the listing below expects: where
        // fresh pairs start is `Generation::fresh`'s own test.
        Generation::seed_fresh(1);
        saved(save_at(&mut card, s, &mut named(name), n));
    }
    let first = at(s, FIRST);
    assert_eq!(
        new_project_id(&mut card, s).out.map(|f| f.file()),
        Ok(first)
    );
    // A second save under a new name: the newer side's name lists.
    saved(save_at(&mut card, s, &mut named("ONE AGAIN"), 1));
    // Headers this firmware refuses, alone or beside a readable side.
    let mut newer = header_bytes(FileKind::Project, 1, "NEWER");
    newer[4] = 2;
    put_side(&mut card, s, pid(7), Side::A, &newer);
    let mut magic = header_bytes(FileKind::Project, 1, "MAGIC");
    magic[0] = b'X';
    put_side(&mut card, s, pid(8), Side::A, &magic);
    put_side(
        &mut card,
        s,
        pid(9),
        Side::B,
        &header_bytes(FileKind::Sound, 1, "A SOUND"),
    );
    put_side(&mut card, s, pid(2), Side::B, &newer);
    // Not a project's name: skipped.
    let out = card.run(s, |s, r| {
        s.write(
            r.volume(),
            FileName::new(Dir::Projects, b"README", b"TXT").expect("a name"),
            &mut |w| w.put(b"hi"),
        )
    });
    out.and_then(|o| o.result).expect("a write");

    let entry = |n: u32, name: Option<&str>, err, generation: Option<u32>| ProjectEntry {
        id: pid(n),
        vol,
        name: name.map(|n| ProjectName::new(n).expect("a name")),
        err,
        generation: generation.map(Generation::new),
    };
    assert_eq!(
        listed(&mut card, s),
        [
            entry(1, Some("ONE AGAIN"), None, Some(2)),
            entry(2, Some("TWO"), Some(FileError::NeedsNewerFirmware), Some(1)),
            entry(5, Some("FIVE"), None, Some(1)),
            entry(7, None, Some(FileError::NeedsNewerFirmware), None),
            entry(8, None, Some(FileError::BadMagic), None),
            entry(9, None, Some(FileError::WrongKind), None),
        ]
    );
    let ten = at(s, 10);
    assert_eq!(new_project_id(&mut card, s).out.map(|f| f.file()), Ok(ten));

    // The last id: the next is refused.
    saved(save_at(&mut card, s, &mut named("LAST"), ProjectId::MAX));
    assert_eq!(
        new_project_id(&mut card, s).out.map(|f| f.file()),
        Err(ProjectNote::NoIds)
    );
}

fn delete_rules<S: Store>(s: &mut S) {
    let mut card = Card::new();
    let (mut a, _) = Project::boxed();
    let (mut b, _) = Project::boxed();
    saved(save_at(&mut card, s, &mut a, 1));
    saved(save_at(&mut card, s, &mut b, 2));
    saved(save_at(&mut card, s, &mut b, 2));
    let two = entry_of(&mut card, s, 2);
    assert_eq!(
        delete_project(&mut card, s, &b, confirm_delete(&two)).out,
        Err(ProjectNote::IsLoaded)
    );
    assert_eq!(listed(&mut card, s).len(), 2, "nothing deleted");
    let one = entry_of(&mut card, s, 1);
    assert_eq!(
        delete_project(&mut card, s, &b, confirm_delete(&one)).out,
        Ok(())
    );
    let left: Vec<_> = listed(&mut card, s).iter().map(|e| e.id).collect();
    assert_eq!(left, [pid(2)]);
    // A NEW project has no id: it guards nothing.
    let (fresh, _) = Project::boxed();
    assert_eq!(
        delete_project(&mut card, s, &fresh, confirm_delete(&two)).out,
        Ok(())
    );
    assert!(listed(&mut card, s).is_empty());
    let first = at(s, FIRST);
    assert_eq!(
        new_project_id(&mut card, s).out.map(|f| f.file()),
        Ok(first)
    );
    assert_eq!(
        delete_project(&mut card, s, &fresh, confirm_delete(&two)).out,
        Err(ProjectNote::FileChanged(Subject::File(pid(2)))),
        "gone since listed"
    );
}

/// A confirmation holds the generation listed: a resave since refuses an
/// overwrite or delete with nothing written; a CLEAR writes NEW.
fn confirmed_writes_refuse_a_moved_file<S: Store>(s: &mut S) {
    let mut card = Card::new();
    let (mut a, _) = full();
    let (mut b, t) = Project::boxed();
    b.set_name(ProjectName::new("B").expect("a name"));
    saved(save_at(&mut card, s, &mut a, 1));
    let e = entry_of(&mut card, s, 1);
    let (over, del) = (confirm_overwrite(&e), confirm_delete(&e));
    saved(save_at(&mut card, s, &mut a, 1));
    let moved = ProjectNote::FileChanged(Subject::Name(a.meta().name()));
    assert_eq!(
        save_project(&mut card, s, &mut b, SaveTo::Over(over)).out,
        moved
    );
    assert_eq!(b.meta().file(), None);
    assert_eq!(delete_project(&mut card, s, &b, del).out, Err(moved));
    let e = entry_of(&mut card, s, 1);
    assert_eq!(e.name, Some(a.meta().name()), "nothing written");

    saved(save_project(&mut card, s, &mut b, SaveTo::Over(confirm_overwrite(&e))).out);
    assert_eq!(b.meta().file(), Some(e.file()));
    assert_eq!(project_status(&b, t), ProjectStatus::Saved);
    let link = LoadLink::new();
    let (mut q, t) = Project::boxed();
    let out = load_listed(&mut card, s, &mut q, t, pid(1), &link);
    assert!(out.note.is_none(), "{:?}", out.note);
    same(&b, &q);

    let e = entry_of(&mut card, s, 1);
    let (other, _) = Project::boxed();
    assert_eq!(
        clear_project(&mut card, s, &other, confirm_overwrite(&e)).out,
        Ok(())
    );
    let (mut q, t) = full();
    q.mark_saved_for_test();
    let out = load_listed(&mut card, s, &mut q, t, pid(1), &link);
    assert!(out.note.is_none(), "{:?}", out.note);
    assert_eq!(project_crc(&q), t.get(), "NEW");
    assert_eq!(project_status(&q, t), ProjectStatus::Pristine);
}

/// Two `new_project_id`s before a save name the same id: the second save
/// finds the pair there and writes nothing.
fn fresh_file_taken_since_is_refused<S: Store>(s: &mut S) {
    let mut card = Card::new();
    let first = new_project_id(&mut card, s).out.expect("an id");
    let second = new_project_id(&mut card, s).out.expect("an id");
    assert_eq!(first.file(), second.file());
    let (mut a, _) = full();
    saved(save_project(&mut card, s, &mut a, SaveTo::Fresh(first)).out);
    let (mut b, _) = Project::boxed();
    assert_eq!(
        save_project(&mut card, s, &mut b, SaveTo::Fresh(second)).out,
        ProjectNote::FileChanged(Subject::Name(a.meta().name()))
    );
    assert_eq!(b.meta().file(), None);
    assert_eq!(entry_of(&mut card, s, FIRST).name, Some(a.meta().name()));
}

fn missing_file<S: Store>(s: &mut S) {
    let mut card = Card::new();
    let (mut p, _) = Project::boxed();
    saved(save_at(&mut card, s, &mut p, 1));
    let (mut q, t) = full();
    q.mark_saved_for_test();
    let before = project_crc(&q);
    let link = LoadLink::new();
    let out = load_listed(&mut card, s, &mut q, t, pid(3), &link);
    assert_eq!(out.note, Some(ProjectNote::Missing(Subject::File(pid(3)))));
    assert!(out.swap.is_none());
    assert_eq!(project_crc(&q), before, "RAM untouched");
    assert_eq!(link.epoch(), 0);
    assert_eq!(
        out.note.map(|n| n.line()),
        Some(Line::new("PROJECT NOT FOUND: P0000003"))
    );
}

/// The load's scratch Sound, as the last read left it.
pub fn scratch_of(p: &Project) -> &Sound {
    p.pool.scratch_ref()
}

/// A neutral ALGO Sound whose first `k` stored params are off neutral:
/// 16 B more every three or so.
fn filler(k: usize) -> Sound {
    let mut s = Sound::neutral(EngineType::Algo);
    let mut n = 0;
    for b in BlockRef::ALL {
        let Some(mut blk) = s.params.block_mut(b) else {
            continue;
        };
        for sp in blk
            .specs()
            .iter()
            .filter(|sp| sp.stored && sp.kind != ParamKind::Enum)
        {
            if n == k {
                return s;
            }
            let v = if blk.get(sp.id) == sp.max {
                sp.min
            } else {
                sp.max
            };
            blk.set(sp.id, v);
            n += 1;
        }
    }
    s
}

/// Fills the arena until `free()` is `c`: a source (its ref no Sound's)
/// for the bulk, then a filler Sound. 16 B left first frees a Part-less
/// slot, as no Sound costs under 48.
pub fn set_free_to(p: &mut Project, c: super::arena::Cost) {
    let left = |p: &Project| {
        p.pool()
            .free()
            .bytes()
            .checked_sub(c.bytes())
            .expect("free() is at least the target")
    };
    if left(p) == 16 {
        let s = SlotId::ALL
            .into_iter()
            .find(|&s| p.pool().get(s).is_some() && p.users(s).is_empty())
            .expect("a slot no Part plays");
        p.pool_clear(s).expect("no users");
    }
    let r = left(p) as usize;
    let sound = |r: usize| r == 48 || r == 64;
    if r > 64 || r == 32 {
        let bulk = if r == 32 { 32 } else { r - 48 };
        let sref = crate::storage::SourceRef {
            crc: 0xF111_0000 + p.pool().source_count() as u32,
            frames: 1,
            rate: 48_000,
        };
        p.source_write(sref, bulk - super::SOURCE_HEAD, |b| b.fill(0))
            .expect("the bulk fits");
    }
    let r = left(p) as usize;
    if sound(r) {
        let slot = p.pool().first_free().expect("a free slot");
        let s = (0..64)
            .map(filler)
            .find(|s| p.pool().needs(slot, s, None).bytes() as usize == r)
            .expect("a filler of that cost");
        p.pool_store(slot, &s).expect("it fits");
    }
    assert_eq!(p.pool().free(), c);
}
