// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A DRUM Part's kit beside its Sound (ADR 0305, private #949): saved into the
//! library's file and brought back by its load, and weighed by a library
//! load's guard, the one replace that takes a kit. Under `bank2` the
//! host's own door is opened: the kit's records and marks are bank 2's
//! (`kit_library_closed_test` has the closed door).

mod common;

use std::ops::ControlFlow;

use chimera_core::dsp::drum::sound::PadSound;
use chimera_core::dsp::drum::types::{ChokeGroup, Kit, Machine, PadId, Tonal};
use chimera_core::dsp::filter::FilterKind;
use chimera_core::name::SoundName;
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;
use chimera_core::project::test_support::save_at;
use chimera_core::project::{
    AdoptError, Confirmed, Edits, FileKit, LibFile, LibNote, LibPage, LibraryKit, LibraryPart,
    LoadLink, PageAt, PartActionKind, PartFrom, PartId, PartSource, PartStatus, Project,
    ProjectNote, ProjectSource, Prompt, ReadKit, ReadPart, ReplaceGuard, Shelf, SoundStatus,
    TemplateCrc, list_library, list_projects, load_project, part_actions, part_status,
    read_library_sound, save_library_part, save_library_sound, sound_status,
};
use chimera_core::storage::{
    BuildStamp, Card, FileError, FileKind, Generation, Header, LibId, RecordTag,
    encode_library_sound, write_file,
};
use chimera_hal::store::{ByteSink, Dir, FileName, ReadSink, Store, StoreError, VolumeId};
use chimera_hal::testkit::{Hooked, MemStore, StoreHook};
use chimera_midi::value::U7;
use common::codec_util::{VecSink, fix_crc, record_offsets};

const ST: BuildStamp = BuildStamp::new("0.4.0", "02e440e2", false);
const P1: PartId = PartId::ALL[0];
const P2: PartId = PartId::ALL[1];
const OTHERS: [EngineType; 4] = [
    EngineType::Algo,
    EngineType::Modal,
    EngineType::Tape,
    EngineType::Va,
];

fn open() {
    #[cfg(feature = "bank2")]
    chimera_core::bank2::DOOR_CELL.open_host();
}

fn card() -> MemStore {
    let mut st = MemStore::new(1);
    let v = st.mount().unwrap();
    st.make_dir(v, Dir::Chimera).unwrap();
    st.make_dir(v, Dir::Sounds).unwrap();
    st
}

/// Part `part` to INIT `e`, whatever the guard asks.
fn init(p: &mut Project, t: TemplateCrc, part: PartId, e: EngineType) {
    let src = PartSource {
        part,
        from: PartFrom::Init(e),
    };
    let c = match ReplaceGuard::check(p, t, src) {
        Ok(c) => c,
        Err(n) => n.into_pending().anyway(p),
    };
    p.replace_part(c).unwrap();
}

/// NEW with Part 1 on INIT DRUM.
fn drum_project() -> (Box<Project>, TemplateCrc) {
    open();
    let (mut p, t) = Project::boxed();
    init(&mut p, t, P1, EngineType::Drum);
    (p, t)
}

/// Every pad of `part`'s kit off its default, and TONAL on pad 5.
fn edit_kit(p: &mut Project, part: PartId) {
    for (i, pad) in PadId::ALL.into_iter().enumerate() {
        let k = p.kit_mut(part).pad_mut(pad);
        k.set_machine(
            if i % 2 == 0 {
                Machine::MetalJingle
            } else {
                Machine::BodyShaker
            }
            .into(),
        );
        k.set_level(U7::new(9 + i as u8).unwrap());
        k.set_choke(ChokeGroup::C);
    }
    let kit = p.kit_mut(part);
    kit.pad_mut(PadId::ALL[3])
        .sound_mut()
        .filter_mut()
        .set_kind(FilterKind::Ladder);
    kit.set_tonal(Tonal::Pad(PadId::ALL[4]));
}

fn listed(st: &mut MemStore, id: LibId) -> LibFile {
    let mut page = Box::new(LibPage::EMPTY);
    list_library(&mut Card::new(), st, Shelf::User, PageAt::First, &mut page)
        .out
        .unwrap();
    let e = page.entries().iter().flatten().find(|e| e.id == id);
    page.file(e.unwrap()).unwrap()
}

/// `p`'s Part `from` saved to the library on `st`, and the Part told, as
/// the UI does.
fn save_part(st: &mut MemStore, p: &mut Project, from: PartId) -> LibFile {
    let name = SoundName::new("KITTEST").unwrap();
    let saved = save_library_part(&mut Card::new(), st, p, from, name, &ST)
        .out
        .expect("saved");
    let id = saved.id();
    p.library_saved(saved);
    listed(st, id.into())
}

/// `e`'s INIT Sound saved alone, with no kit: as every library file was
/// before ADR 0305.
fn sound_file(st: &mut MemStore, e: EngineType) -> LibFile {
    let mut s = Sound::init(e);
    s.name = SoundName::new("A SOUND").unwrap();
    let id = save_library_sound(&mut Card::new(), st, &s, s.name, &ST)
        .out
        .unwrap();
    listed(st, id.into())
}

/// Both questions of a load of `file` into `to`: the confirmation, or
/// the first prompt.
fn ask(
    q: &Project,
    t: TemplateCrc,
    to: PartId,
    file: LibFile,
) -> Result<Confirmed<LibraryKit>, Prompt> {
    let c = ReplaceGuard::check(q, t, LibraryPart { part: to, file }).map_err(|n| n.prompt())?;
    ReplaceGuard::kit(q, t, c).map_err(|n| n.prompt())
}

/// Both questions, each answered REPLACE if asked.
fn go(q: &Project, t: TemplateCrc, to: PartId, file: LibFile) -> Confirmed<LibraryKit> {
    let c = match ReplaceGuard::check(q, t, LibraryPart { part: to, file }) {
        Ok(c) => c,
        Err(n) => n.into_pending().anyway(q),
    };
    match ReplaceGuard::kit(q, t, c) {
        Ok(c) => c,
        Err(n) => n.into_pending().anyway(q),
    }
}

fn read(
    st: &mut MemStore,
    q: &mut Project,
    t: TemplateCrc,
    to: PartId,
    file: LibFile,
) -> Result<ReadPart, LibNote> {
    let c = go(q, t, to, file);
    read_library_sound(&mut Card::new(), st, q, c).out
}

/// `file` loaded into `q`'s Part `to`, every question answered REPLACE.
fn load(st: &mut MemStore, q: &mut Project, t: TemplateCrc, to: PartId, file: LibFile) {
    let r = read(st, q, t, to, file).expect("read");
    q.adopt(r, None).expect("adopt");
}

struct All(Vec<u8>);

impl ReadSink for All {
    fn begin(&mut self, _: u32) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
    fn chunk(&mut self, b: &[u8]) -> ControlFlow<()> {
        self.0.extend_from_slice(b);
        ControlFlow::Continue(())
    }
}

/// The record tags of `file`'s A side, in order.
fn tags(st: &mut MemStore, file: LibFile) -> Vec<u16> {
    let v = st.mount().unwrap();
    let f = FileName::new(Dir::Sounds, &file.id.stem(), b"A").unwrap();
    let mut all = All(Vec::new());
    st.read(v, f, &mut all).unwrap();
    record_offsets(&all.0)
        .into_iter()
        .map(|o| u16::from_le_bytes([all.0[o], all.0[o + 1]]))
        .collect()
}

const KIT: u16 = 0x0024;
const KIT_SOUND: u16 = 0x0025;

#[test]
fn a_drum_parts_kit_goes_to_the_library_and_back() {
    let (mut p, t) = drum_project();
    edit_kit(&mut p, P1);
    let want: Kit = *p.kit(P1);
    assert_ne!(want, Kit::DEFAULT);
    let mut st = card();
    let file = save_part(&mut st, &mut p, P1);
    let tags = tags(&mut st, file);
    assert_eq!(tags.iter().filter(|&&t| t == KIT).count(), 1);
    assert_eq!(tags.iter().filter(|&&t| t == KIT_SOUND).count(), 12);

    // Into another Part of the same project.
    load(&mut st, &mut p, t, P2, file);
    assert_eq!(p.part(P2).sound.engine(), EngineType::Drum);
    assert_eq!(*p.kit(P2), want);
    assert_eq!(part_status(&p, P2), PartStatus::Clean);

    // Into a fresh project.
    let (mut q, t) = Project::boxed();
    load(&mut st, &mut q, t, P1, file);
    assert_eq!(*q.kit(P1), want);
    assert_eq!(part_status(&q, P1), PartStatus::Clean);
}

#[test]
fn a_library_load_replaces_the_kit_that_was_there() {
    let (mut p, _) = drum_project();
    edit_kit(&mut p, P1);
    let want = *p.kit(P1);
    let mut st = card();
    let file = save_part(&mut st, &mut p, P1);

    let (mut q, t) = drum_project();
    q.kit_mut(P1)
        .pad_mut(PadId::ALL[0])
        .set_machine(Machine::PlainImpulse.into());
    assert_eq!(ask(&q, t, P1, file).unwrap_err(), Prompt::KitUnsaved);
    load(&mut st, &mut q, t, P1, file);
    assert_eq!(*q.kit(P1), want);
}

#[test]
fn a_drum_file_with_no_kit_loads_the_default_kit_not_a_stale_one() {
    open();
    let mut st = card();
    let file = sound_file(&mut st, EngineType::Drum);
    let (mut q, t) = Project::boxed();
    edit_kit(&mut q, P1);
    let r = read(&mut st, &mut q, t, P1, file).unwrap();
    assert!(matches!(r.kit(), ReadKit::Found(f) if f.kit() == FileKit::Absent));
    q.adopt(r, None).unwrap();
    assert_eq!(q.part(P1).sound.engine(), EngineType::Drum);
    assert_eq!(*q.kit(P1), Kit::DEFAULT);
    assert_eq!(part_status(&q, P1), PartStatus::Clean);
}

/// T3: a read is adopted once, and only while the scratch is its own.
#[test]
fn an_earlier_reads_kit_never_lands() {
    let (mut p, _) = drum_project();
    edit_kit(&mut p, P1);
    let mut st = card();
    let with_kit = save_part(&mut st, &mut p, P1);
    let without = sound_file(&mut st, EngineType::Drum);

    let (mut q, t) = Project::boxed();
    let first = read(&mut st, &mut q, t, P1, with_kit).unwrap();
    let second = read(&mut st, &mut q, t, P1, without).unwrap();
    // The scratch is the second read's now.
    assert_eq!(q.adopt(first, None), Err(AdoptError::Changed));
    assert_eq!(*q.kit(P1), Kit::DEFAULT);
    q.adopt(second, None).unwrap();
    assert_eq!(*q.kit(P1), Kit::DEFAULT);
}

#[test]
fn a_sound_of_any_other_engine_leaves_the_parts_kit_and_asks_nothing() {
    for e in OTHERS {
        let mut st = card();
        let file = sound_file(&mut st, e);
        let (mut q, t) = drum_project();
        edit_kit(&mut q, P1);
        let kit = *q.kit(P1);
        // The listing knows the file is not DRUM's: the kit is not at risk.
        assert!(ask(&q, t, P1, file).is_ok(), "{e:?}");
        load(&mut st, &mut q, t, P1, file);
        assert_eq!(q.part(P1).sound.engine(), e);
        assert_eq!(*q.kit(P1), kit, "{e:?}");
        // Out of play, the kit is no edit of the Part's.
        assert_eq!(part_status(&q, P1), PartStatus::Clean, "{e:?}");
        // The Part's own save, on this engine, writes no kit record.
        let own = save_part(&mut st, &mut q, P1);
        let tags = tags(&mut st, own);
        assert!(!tags.contains(&KIT) && !tags.contains(&KIT_SOUND), "{e:?}");
    }
}

/// C-b: a kit edited on DRUM, the Part then on another engine (the kit
/// kept, dormant): a DRUM library load would replace it, so it asks, and
/// an edit after the answer refuses the adopt.
#[test]
fn a_dormant_kit_asks_before_a_drum_library_load() {
    for e in OTHERS {
        let (mut src, _) = drum_project();
        let mut st = card();
        let file = save_part(&mut st, &mut src, P1);
        let (mut p, t) = drum_project();
        edit_kit(&mut p, P1);
        let kit = *p.kit(P1);
        init(&mut p, t, P1, e);
        assert_eq!(*p.kit(P1), kit, "{e:?}: the switch keeps the kit");
        assert_eq!(
            ask(&p, t, P1, file).unwrap_err(),
            Prompt::KitUnsaved,
            "{e:?}"
        );

        let r = read(&mut st, &mut p, t, P1, file).unwrap();
        p.kit_mut(P1)
            .pad_mut(PadId::ALL[0])
            .set_level(U7::new(1).unwrap());
        assert_eq!(p.adopt(r, None), Err(AdoptError::Changed), "{e:?}");
        assert_eq!(p.part(P1).sound.engine(), e);
    }
}

/// The witness covers the kit in every state: a default kit edited after
/// the confirmation refuses too.
#[test]
fn a_kit_edit_after_the_confirmation_refuses_the_adopt() {
    let (mut src, _) = drum_project();
    let mut st = card();
    let file = save_part(&mut st, &mut src, P1);
    let (mut p, t) = drum_project();
    assert!(ask(&p, t, P1, file).is_ok(), "a default kit asks nothing");
    let r = read(&mut st, &mut p, t, P1, file).unwrap();
    p.kit_mut(P1)
        .pad_mut(PadId::ALL[0])
        .set_machine(Machine::PlainSine.into());
    let kit = *p.kit(P1);
    assert_eq!(p.adopt(r, None), Err(AdoptError::Changed));
    assert_eq!(*p.kit(P1), kit);
}

/// I-b: a kit edited, the project saved and loaded again: the project
/// file is its only copy, so a DRUM library load still asks.
#[test]
fn a_kit_from_a_project_load_asks_before_a_drum_library_load() {
    let (mut src, _) = drum_project();
    let mut st = card();
    let file = save_part(&mut st, &mut src, P1);
    let (mut p, _) = drum_project();
    edit_kit(&mut p, P1);
    let kit = *p.kit(P1);
    let mut card = Card::new();
    let note = save_at(&mut card, &mut st, &mut p, 1);
    assert!(matches!(note, ProjectNote::Saved(_)), "{note:?}");
    let (mut q, tq) = Project::boxed();
    let mut found = None;
    let listed = list_projects(&mut card, &mut st, &mut |e| found = Some(e));
    assert!(listed.note.is_none(), "{:?}", listed.note);
    let e = found.unwrap();
    let from = ProjectSource::File {
        id: e.id,
        vol: e.vol,
    };
    let c = ReplaceGuard::check(&q, tq, from).unwrap();
    let out = load_project(&mut card, &mut st, &mut q, c, &LoadLink::new());
    assert!(out.note.is_none(), "{:?}", out.note);
    assert_eq!(*q.kit(P1), kit);
    assert_eq!(part_status(&q, P1), PartStatus::Edited(Edits::Kit));
    assert_eq!(ask(&q, tq, P1, file).unwrap_err(), Prompt::KitUnsaved);
}

/// An INIT load leaves the kit on the Part, so it never asks about it.
/// (A slot's kit lands, ADR 0391: `a_drum_slot_holds_its_kit`.)
#[test]
fn a_kit_edit_never_asks_before_an_init_load() {
    let (mut p, t) = drum_project();
    edit_kit(&mut p, P1);
    let kit = *p.kit(P1);
    assert_eq!(sound_status(p.part(P1), p.pool()), SoundStatus::Clean);
    assert_eq!(part_status(&p, P1), PartStatus::Edited(Edits::Kit));
    for e in OTHERS.into_iter().chain([EngineType::Drum]) {
        let src = PartSource {
            part: P1,
            from: PartFrom::Init(e),
        };
        let c = ReplaceGuard::check(&p, t, src).expect("no prompt");
        // Nor does a kit edit after the confirmation refuse it.
        p.kit_mut(P1)
            .pad_mut(PadId::ALL[0])
            .set_choke(ChokeGroup::A);
        p.kit_mut(P1)
            .pad_mut(PadId::ALL[0])
            .set_choke(ChokeGroup::C);
        p.replace_part(c).unwrap();
        assert_eq!(*p.kit(P1), kit, "{e:?}");
    }
}

/// T2: the one total match.
#[test]
fn a_parts_status_names_what_is_edited() {
    use chimera_core::project::KitState::{Edited, Kept};
    use chimera_core::project::SlotId;
    let s = SlotId::ALL[3];
    let of = PartStatus::of;
    assert_eq!(of(SoundStatus::Clean, Kept), PartStatus::Clean);
    assert_eq!(of(SoundStatus::Stale(s), Kept), PartStatus::Stale(s));
    assert_eq!(
        of(SoundStatus::Edited, Kept),
        PartStatus::Edited(Edits::Sound)
    );
    assert_eq!(
        of(SoundStatus::Clean, Edited),
        PartStatus::Edited(Edits::Kit)
    );
    assert_eq!(
        of(SoundStatus::Stale(s), Edited),
        PartStatus::Edited(Edits::Kit)
    );
    assert_eq!(
        of(SoundStatus::Edited, Edited),
        PartStatus::Edited(Edits::Both)
    );

    let (mut p, _) = drum_project();
    assert_eq!(part_status(&p, P1), PartStatus::Clean);
    let pad = PadId::ALL[2];
    let was = p.kit(P1).pad(pad).machine();
    p.kit_mut(P1)
        .pad_mut(pad)
        .set_machine(Machine::PlainSine.into());
    assert_eq!(part_status(&p, P1), PartStatus::Edited(Edits::Kit));
    p.edit_part(P1).sound.params.out.volume = 0.1;
    assert_eq!(part_status(&p, P1), PartStatus::Edited(Edits::Both));
    // Turned back to the default, the kit is no edit.
    p.kit_mut(P1).pad_mut(pad).set_machine(was);
    assert_eq!(part_status(&p, P1), PartStatus::Edited(Edits::Sound));
}

/// T7: a library save's `SavedPart` marks the kit as the library's; a
/// slot save holds it in the slot (ADR 0391). Either makes it safe.
#[test]
fn a_library_or_slot_save_holds_the_kit() {
    let (mut src, _) = drum_project();
    let mut st = card();
    let file = save_part(&mut st, &mut src, P1);
    let (mut p, t) = drum_project();
    edit_kit(&mut p, P1);
    assert_eq!(ask(&p, t, P1, file).unwrap_err(), Prompt::KitUnsaved);

    // To a slot: the kit goes with the Sound, nothing to lose.
    let new_slot = part_actions(&p, P1)
        .iter()
        .find(|a| matches!(a.kind(), PartActionKind::NewSlot(_)))
        .unwrap();
    p.apply_part_action(new_slot).unwrap();
    assert_eq!(
        part_status(&p, P1),
        PartStatus::Clean,
        "a slot save holds the kit"
    );
    assert!(
        ask(&p, t, P1, file).is_ok(),
        "a kit in the Part's slot needs no question"
    );
    // Edited again, it is in no slot again.
    p.kit_mut(P1)
        .pad_mut(PadId::ALL[0])
        .set_choke(ChokeGroup::A);
    assert_eq!(
        part_status(&p, P1),
        PartStatus::Edited(Edits::Kit),
        "a kit edit after the slot save is unsaved again"
    );
    assert_eq!(ask(&p, t, P1, file).unwrap_err(), Prompt::KitUnsaved);

    // To the library: saved, and still asking until the Part is told.
    let name = SoundName::new("MINE").unwrap();
    let saved = save_library_part(&mut Card::new(), &mut st, &p, P1, name, &ST)
        .out
        .unwrap();
    assert!(saved.kit().is_some());
    assert_eq!(ask(&p, t, P1, file).unwrap_err(), Prompt::KitUnsaved);
    p.library_saved(saved);
    assert!(ask(&p, t, P1, file).is_ok());
    assert_eq!(part_status(&p, P1), PartStatus::Clean);
    // Edited again, it is in no file again.
    p.kit_mut(P1).set_tonal(Tonal::Off);
    assert_eq!(ask(&p, t, P1, file).unwrap_err(), Prompt::KitUnsaved);
}

/// The Sound's question comes first, then the kit's.
#[test]
fn an_edited_sound_asks_first_then_the_kit() {
    let (mut src, _) = drum_project();
    let mut st = card();
    let file = save_part(&mut st, &mut src, P1);
    let (mut p, t) = drum_project();
    edit_kit(&mut p, P1);
    p.edit_part(P1).sound.params.out.volume = 0.1;
    let n = ReplaceGuard::check(&p, t, LibraryPart { part: P1, file }).unwrap_err();
    assert_eq!(n.prompt(), Prompt::SavePartFirst);
    let c = n.into_pending().anyway(&p);
    let n = ReplaceGuard::kit(&p, t, c).unwrap_err();
    assert_eq!(n.prompt(), Prompt::KitUnsaved);
    // A Sound edit between the two answers refuses the adopt.
    let c = n.into_pending().anyway(&p);
    let r = read_library_sound(&mut Card::new(), &mut st, &mut p, c)
        .out
        .unwrap();
    p.edit_part(P1).sound.params.out.volume = 0.2;
    assert_eq!(p.adopt(r, None), Err(AdoptError::Changed));
}

#[test]
fn new_brings_the_default_kit() {
    let (mut p, t) = drum_project();
    edit_kit(&mut p, P1);
    let mut st = card();
    let mut card = Card::new();
    let c = match ReplaceGuard::check(&p, t, ProjectSource::New) {
        Ok(c) => c,
        Err(n) => n.into_pending().anyway(&p),
    };
    let out = load_project(&mut card, &mut st, &mut p, c, &LoadLink::new());
    assert!(out.note.is_none(), "{:?}", out.note);
    init(&mut p, t, P1, EngineType::Drum);
    assert_eq!(*p.kit(P1), Kit::DEFAULT);
    assert_eq!(part_status(&p, P1), PartStatus::Clean);
}

/// A library file of `s`'s records, then `extra`, as `S0000001.A`, listed.
fn raw(st: &mut MemStore, s: &Sound, extra: &[(RecordTag, Vec<u8>)], first: bool) -> LibFile {
    let h = Header {
        kind: FileKind::Sound,
        generation: Generation::FIRST,
        name: Some(s.name),
    };
    let mut sink = VecSink(Vec::new());
    write_file(&mut sink, &h, &mut |w| {
        if first {
            for (t, p) in extra {
                w.put(*t, p)?;
            }
        }
        encode_library_sound(s, &ST, None, w)?;
        if !first {
            for (t, p) in extra {
                w.put(*t, p)?;
            }
        }
        Ok(())
    })
    .unwrap();
    let id = LibId::new(1).unwrap();
    let v = st.mount().unwrap();
    let f = FileName::new(Dir::Sounds, &id.stem(), b"A").unwrap();
    st.write(v, f, &mut |b: &mut dyn ByteSink| b.put(&sink.0))
        .unwrap();
    listed(st, id)
}

fn kit_rec() -> (RecordTag, Vec<u8>) {
    (RecordTag::Kit, vec![0; 157])
}

fn pad_rec(pad: u8) -> (RecordTag, Vec<u8>) {
    let mut b = vec![0; 58];
    b[0] = pad;
    (RecordTag::KitSound, b)
}

/// What a read of `s` with `extra` records says.
fn read_raw(s: &Sound, extra: &[(RecordTag, Vec<u8>)], first: bool) -> Result<ReadPart, LibNote> {
    open();
    let mut st = card();
    let file = raw(&mut st, s, extra, first);
    let (mut q, t) = Project::boxed();
    edit_kit(&mut q, P1);
    let kit = *q.kit(P1);
    let r = read(&mut st, &mut q, t, P1, file);
    assert_eq!(*q.kit(P1), kit, "a read lands nothing");
    r
}

fn named(e: EngineType) -> Sound {
    let mut s = Sound::init(e);
    s.name = SoundName::new("RAW").unwrap();
    s
}

/// T5, T6: every kit record is checked in pass 1, by the project's rules.
#[test]
fn a_malformed_kit_refuses_the_file() {
    let drum = named(EngineType::Drum);
    let refused =
        |extra: &[(RecordTag, Vec<u8>)], first| read_raw(&drum, extra, first).unwrap_err();
    let (bounds, corrupt) = (
        LibNote::File(FileError::Bounds),
        LibNote::File(FileError::Corrupt),
    );
    // The wrong length.
    assert_eq!(refused(&[(RecordTag::Kit, vec![0; 10])], false), bounds);
    assert_eq!(
        refused(&[kit_rec(), (RecordTag::KitSound, vec![0; 9])], false),
        bounds
    );
    // A pad there is none of.
    assert_eq!(refused(&[kit_rec(), pad_rec(12)], false), bounds);
    // A second `Kit`, a pad's second `KitSound`.
    assert_eq!(refused(&[kit_rec(), kit_rec()], false), corrupt);
    assert_eq!(
        refused(&[kit_rec(), pad_rec(3), pad_rec(3)], false),
        corrupt
    );
    // A kit in part: pad sounds with no `Kit`.
    assert_eq!(refused(&[pad_rec(0), pad_rec(1)], false), corrupt);
    // VARIETY (ADR 0372): the wrong length, a second, or with no `Kit`.
    assert_eq!(
        refused(&[kit_rec(), (RecordTag::KitVariety, vec![0; 12])], false),
        bounds
    );
    assert_eq!(
        refused(&[kit_rec(), variety_rec(), variety_rec()], false),
        corrupt
    );
    assert_eq!(refused(&[variety_rec()], false), corrupt);
    // Before `Engine`.
    assert_eq!(refused(&[kit_rec()], true), corrupt);
    // In a file of any other engine.
    for e in OTHERS {
        let s = named(e);
        assert_eq!(
            read_raw(&s, &[kit_rec()], false).unwrap_err(),
            corrupt,
            "{e:?}"
        );
        assert_eq!(
            read_raw(&s, &[pad_rec(0)], false).unwrap_err(),
            corrupt,
            "{e:?}"
        );
        assert_eq!(
            read_raw(&s, &[variety_rec()], false).unwrap_err(),
            corrupt,
            "{e:?}"
        );
    }
}

/// A `KitVariety` payload: pad 1 at 64, KIT at 150 %.
fn variety_rec() -> (RecordTag, Vec<u8>) {
    let mut bytes = vec![0; 13];
    bytes[0] = 64;
    bytes[12] = 150;
    (RecordTag::KitVariety, bytes)
}

/// ADR 0372: a varied kit's VARIETY goes to the library and back; a kit
/// that doesn't vary writes no record.
#[test]
fn a_kits_variety_goes_to_the_library_and_back() {
    use chimera_core::dsp::drum::types::{KitVariety, Variety};
    let (mut project, _) = drum_project();
    edit_kit(&mut project, P1);
    let mut st = card();
    let plain = save_part(&mut st, &mut project, P1);
    assert!(!tags(&mut st, plain).contains(&RecordTag::KitVariety.code()));
    let kit = project.kit_mut(P1);
    kit.pad_mut(PadId::ALL[7])
        .set_variety(Variety::new(U7::new(96).unwrap()));
    kit.set_variety(KitVariety::new(180).unwrap());
    let want: Kit = *project.kit(P1);
    let file = save_part(&mut st, &mut project, P1);
    let saved = tags(&mut st, file);
    assert_eq!(
        saved
            .iter()
            .filter(|&&tag| tag == RecordTag::KitVariety.code())
            .count(),
        1
    );
    let (mut loaded, template) = Project::boxed();
    load(&mut st, &mut loaded, template, P1, file);
    assert_eq!(*loaded.kit(P1), want);
    assert_eq!(part_status(&loaded, P1), PartStatus::Clean);
}

/// ADR 0269: a `Kit` with some pads' sounds missing loads, and those
/// pads take the Sound's FILTER and AMP. Its coded values this firmware
/// reads as others count as a skip.
#[test]
fn a_kit_with_pad_sounds_missing_takes_the_sounds() {
    let drum = named(EngineType::Drum);
    open();
    let mut st = card();
    let file = raw(&mut st, &drum, &[kit_rec(), pad_rec(2)], false);
    let (mut q, t) = Project::boxed();
    let r = read(&mut st, &mut q, t, P1, file).unwrap();
    let ReadKit::Found(found) = r.kit() else {
        panic!("the door is open");
    };
    assert!(matches!(found.kit(), FileKit::Whole(own) if own.contains(PadId::ALL[2])));
    assert!(found.lossy(), "all-zero pads are not what a save writes");
    assert!(r.read().skips > 0);
    q.adopt(r, None).unwrap();
    let from_sound = PadSound::from_sound(&q.part(P1).sound.params);
    assert_eq!(*q.kit(P1).pad(PadId::ALL[0]).sound(), from_sound);
    assert_ne!(*q.kit(P1).pad(PadId::ALL[2]).sound(), from_sound);
    // The library holds this kit: it asks nothing more.
    assert!(ask(&q, t, P1, file).is_ok());
}

/// MemStore, each library file's second `KitSound` rewritten as its
/// first pad's as it is written: a file whose Sound is whole and whose
/// kit is not.
struct BadKit;

impl StoreHook for BadKit {
    fn write(
        &mut self,
        store: &mut MemStore,
        vol: VolumeId,
        file: FileName,
        body: &mut dyn FnMut(&mut dyn ByteSink) -> Result<(), StoreError>,
    ) -> Result<u32, StoreError> {
        let mut sink = VecSink(Vec::new());
        body(&mut sink)?;
        let mut bytes = sink.0;
        let pads: Vec<usize> = record_offsets(&bytes)
            .into_iter()
            .filter(|&o| {
                bytes.len() > o + 4 && u16::from_le_bytes([bytes[o], bytes[o + 1]]) == KIT_SOUND
            })
            .collect();
        if let [first, second, ..] = pads[..] {
            bytes[second + 4] = bytes[first + 4];
            fix_crc(&mut bytes);
        }
        store.write(vol, file, &mut |s: &mut dyn ByteSink| s.put(&bytes))
    }
}

/// T6: a save reads its file back with the kit's check too. A kit that
/// reached the card malformed fails the save and leaves no file, where
/// the Sound's check alone would pass it.
#[test]
fn a_saves_read_back_checks_the_kit() {
    let (mut p, _) = drum_project();
    edit_kit(&mut p, P1);
    let mut st = Hooked {
        store: card(),
        hook: BadKit,
    };
    let name = SoundName::new("BAD KIT").unwrap();
    let out = save_library_part(&mut Card::new(), &mut st, &p, P1, name, &ST).out;
    assert_eq!(out.unwrap_err(), LibNote::File(FileError::Corrupt));
    let v = st.store.mount().unwrap();
    let mut left = 0;
    st.store
        .list(v, Dir::Sounds, &mut |_, _| left += 1)
        .unwrap();
    assert_eq!(left, 0, "the failed save's file is deleted");
    // Another engine's Part has no kit to spoil: it saves.
    assert!(
        save_library_part(&mut Card::new(), &mut st, &p, P2, name, &ST)
            .out
            .is_ok()
    );
}

/// T9: only a library Part's readers accept a kit record: the Sound's
/// own check refuses one, as it always did.
#[test]
fn the_sounds_own_check_still_refuses_a_kit_record() {
    let drum = named(EngineType::Drum);
    let h = Header {
        kind: FileKind::Sound,
        generation: Generation::FIRST,
        name: Some(drum.name),
    };
    let mut sink = VecSink(Vec::new());
    write_file(&mut sink, &h, &mut |w| {
        encode_library_sound(&drum, &ST, None, w)?;
        w.put(RecordTag::Kit, &[0; 157])
    })
    .unwrap();
    let r = common::codec_util::pass(&mut Sound::init(EngineType::Algo), &sink.0, false);
    assert_eq!(r, Err(FileError::Corrupt));
}

/// The kit's question trusts the listing's engine; the read re-peeks it:
/// a file whose engine is not the one listed is FILE CHANGED, so a kit no
/// question weighed never lands (private #1060).
#[test]
fn a_file_whose_engine_is_not_the_listed_one_is_changed() {
    let mut st = card();
    let (mut p, _) = drum_project();
    edit_kit(&mut p, P1);
    let mut file = save_part(&mut st, &mut p, P1);
    assert_eq!(file.engine, Some(EngineType::Drum));
    file.engine = Some(EngineType::Va);
    let (mut q, t) = drum_project();
    edit_kit(&mut q, P1);
    assert!(ask(&q, t, P1, file).is_ok(), "listed VA: no kit question");
    let r = read(&mut st, &mut q, t, P1, file);
    assert!(matches!(r, Err(LibNote::Changed)), "read the listed engine");
}

/// A DRUM library file whose Sound a project slot already holds without
/// its kit (a demo project's, or one saved before the kit was) still
/// lands the file's kit: the load dedupes onto the slot.
#[test]
fn a_deduped_drum_load_still_lands_the_files_kit() {
    let (mut saver, _) = drum_project();
    edit_kit(&mut saver, P1);
    let want = *saver.kit(P1);
    let mut st = card();
    let file = save_part(&mut st, &mut saver, P1);

    // The file's Sound in a slot, without its kit, and Part 2 playing it.
    let (mut project, template) = drum_project();
    let mut snd = Sound::clone(&saver.part(P1).sound);
    snd.name = SoundName::new("KITTEST").unwrap();
    let slot = project.pool().first_free().unwrap();
    project.pool_store(slot, &snd).unwrap();
    let to = PartSource {
        part: P2,
        from: PartFrom::Slot(slot),
    };
    let onto = ReplaceGuard::check(&project, template, to).unwrap();
    project.replace_part(onto).unwrap();
    let reading = read(&mut st, &mut project, template, P2, file).unwrap();
    let adopted = project.adopt(reading, None).unwrap();
    assert!(adopted.deduped, "the slot should hold the file's Sound");
    assert_eq!(*project.kit(P2), want);
}

/// private #1050, ADR 0391: a DRUM slot holds its kit. SAVE TO PROJ, a
/// load into another Part, RELOAD and a project's save and load carry
/// it, and a Part on it reads Clean.
#[test]
fn a_drum_slot_holds_its_kit() {
    use chimera_core::project::Origin;
    let (mut proj, template) = drum_project();
    edit_kit(&mut proj, P1);
    let kit = *proj.kit(P1);
    let new_slot = part_actions(&proj, P1)
        .iter()
        .find(|action| matches!(action.kind(), PartActionKind::NewSlot(_)))
        .unwrap();
    proj.apply_part_action(new_slot).unwrap();
    let Origin::Slot { slot, .. } = proj.part(P1).origin() else {
        panic!("saved to a slot");
    };
    assert_eq!(
        part_status(&proj, P1),
        PartStatus::Clean,
        "SAVE TO PROJ holds the kit"
    );

    // Into another Part: the slot's kit, Clean.
    let into_p2 = PartSource {
        part: P2,
        from: PartFrom::Slot(slot),
    };
    let confirmed = ReplaceGuard::check(&proj, template, into_p2).expect("P2 has nothing to lose");
    proj.replace_part(confirmed).unwrap();
    assert_eq!(*proj.kit(P2), kit, "the slot's kit lands on another Part");
    assert_eq!(
        part_status(&proj, P2),
        PartStatus::Clean,
        "that Part reads Clean"
    );

    // RELOAD over a kit edit asks first, then brings the slot's kit back.
    proj.kit_mut(P1).set_tonal(Tonal::Off);
    assert_eq!(
        part_status(&proj, P1),
        PartStatus::Edited(Edits::Kit),
        "a kit edit reads Edited"
    );
    let reload = PartSource {
        part: P1,
        from: PartFrom::Slot(slot),
    };
    let notice = ReplaceGuard::check(&proj, template, reload).unwrap_err();
    assert_eq!(
        notice.prompt(),
        Prompt::SavePartFirst,
        "RELOAD over an unsaved kit asks first"
    );
    let confirmed = notice.into_pending().anyway(&proj);
    proj.replace_part(confirmed).unwrap();
    assert_eq!(*proj.kit(P1), kit, "RELOAD brings the slot's kit back");
    assert_eq!(
        part_status(&proj, P1),
        PartStatus::Clean,
        "and the Part reads Clean"
    );

    // A project's save and load: the slot keeps its kit, its Parts Clean.
    let mut st = card();
    let mut card = Card::new();
    let note = save_at(&mut card, &mut st, &mut proj, 1);
    assert!(matches!(note, ProjectNote::Saved(_)), "{note:?}");
    let (mut loaded, tq) = Project::boxed();
    let mut found = None;
    let listed = list_projects(&mut card, &mut st, &mut |entry| found = Some(entry));
    assert!(listed.note.is_none(), "{:?}", listed.note);
    let entry = found.unwrap();
    let from = ProjectSource::File {
        id: entry.id,
        vol: entry.vol,
    };
    let confirmed = ReplaceGuard::check(&loaded, tq, from).unwrap();
    let out = load_project(&mut card, &mut st, &mut loaded, confirmed, &LoadLink::new());
    assert!(out.note.is_none(), "{:?}", out.note);
    for part in [P1, P2] {
        assert_eq!(*loaded.kit(part), kit, "{part:?}");
        assert_eq!(part_status(&loaded, part), PartStatus::Clean, "{part:?}");
    }
    // And the loaded slot's RELOAD lands it.
    loaded.kit_mut(P2).set_tonal(Tonal::Off);
    let reload = PartSource {
        part: P2,
        from: PartFrom::Slot(slot),
    };
    let confirmed = ReplaceGuard::check(&loaded, tq, reload)
        .unwrap_err()
        .into_pending()
        .anyway(&loaded);
    loaded.replace_part(confirmed).unwrap();
    assert_eq!(
        *loaded.kit(P2),
        kit,
        "a loaded project's slot still lands its kit"
    );
}

/// ADR 0391: an entry with no kit (a 0.4 project's) leaves the Part's,
/// and another engine's entry never holds one.
#[test]
fn a_slot_with_no_kit_leaves_the_parts() {
    use chimera_core::project::{Origin, SlotId};
    let (mut proj, template) = drum_project();
    let bare = SlotId::ALL[20];
    proj.pool_store(bare, &Sound::init(EngineType::Drum))
        .unwrap();
    edit_kit(&mut proj, P1);
    let kit = *proj.kit(P1);
    let src = PartSource {
        part: P1,
        from: PartFrom::Slot(bare),
    };
    let confirmed = match ReplaceGuard::check(&proj, template, src) {
        Ok(confirmed) => confirmed,
        Err(notice) => notice.into_pending().anyway(&proj),
    };
    proj.replace_part(confirmed).unwrap();
    assert_eq!(*proj.kit(P1), kit, "a slot with no kit leaves the Part's");
    // Read as kit-edited until saved: the slot holds no kit.
    assert_eq!(
        part_status(&proj, P1),
        PartStatus::Edited(Edits::Kit),
        "a 0.4 slot's Part reads kit-edited"
    );

    for engine in OTHERS {
        init(&mut proj, template, P2, engine);
        edit_kit(&mut proj, P2);
        let new_slot = part_actions(&proj, P2)
            .iter()
            .find(|action| matches!(action.kind(), PartActionKind::NewSlot(_)))
            .unwrap();
        proj.apply_part_action(new_slot).unwrap();
        let Origin::Slot { slot, .. } = proj.part(P2).origin() else {
            panic!("saved to a slot");
        };
        // As a Sound stored with no Part (no kit) is written.
        let alone = SlotId::ALL[21];
        let sound = proj.part(P2).sound.clone();
        proj.pool_store(alone, &sound).unwrap();
        let pool = proj.pool();
        assert_eq!(
            pool.get(slot).unwrap().bytes(),
            pool.get(alone).unwrap().bytes(),
            "{engine:?}: the Sound's alone"
        );
    }
}
