// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `rm /CHIMERA/TAPES/<CRC>.SRC` through the console (`source_rm`): a
//! sealed source the open project doesn't use goes; one its pool holds or
//! a Part plays stays, `ERR rm: the open project uses it`; a missing one
//! is `not found`; a path that isn't a source's is refused by the parse.

#![cfg(all(feature = "card-put", feature = "source-writer"))]

use chimera_core::console::{
    CardAnswer, Console, Frame, Out, Refusal, Request, RmArg, Stalled, Stats, Unit, answer,
    rm_source, source_used,
};
use chimera_core::dsp::tape_engine::read::Shape;
use chimera_core::name::SoundName;
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;
use chimera_core::project::{PartFrom, PartId, PartSource, SlotId, SourceId, SourceRef};
use chimera_core::storage::{
    Card, SourceHead, SourceLayout, Stem, WholeShape, source_crc, source_name, write_descriptor,
    write_source,
};
use chimera_core::ui::UiState;
use chimera_core::ui::theme_settings::{ThemeSettings, palette};
#[cfg(feature = "midi-map")]
use chimera_core::{
    MidiChannel,
    midi_in::{CtrlEvent, Port},
    ui::midi_settings::MidiSettings,
};
use chimera_hal::FB_SIZE;
use chimera_hal::store::{DeleteSource, Store, StoreError};
use chimera_hal::testkit::MemStore;
#[cfg(feature = "midi-map")]
use chimera_midi::{
    ctl::Ctl,
    value::{Channel, U7},
};

/// The unit over a UI and a card, as the shells give `rm_source`.
struct Unitish<'a> {
    ui: &'a UiState,
    card: &'a mut MemStore,
    fb: Box<[u16; FB_SIZE]>,
}

impl Unit for Unitish<'_> {
    fn ui(&self) -> &UiState {
        self.ui
    }
    fn stats(&mut self) -> Option<Stats> {
        None
    }
    fn bench(&self) -> Option<&str> {
        None
    }
    fn card(&mut self) -> Option<CardAnswer> {
        None
    }
    fn frame(&self) -> Frame<'_> {
        Frame {
            fb: &self.fb,
            palette: palette(&ThemeSettings::DEFAULT),
        }
    }
    fn dfu(&mut self) -> Option<()> {
        None
    }
    fn boot(&self) -> Option<chimera_core::boot::BootSeen> {
        None
    }
    fn usb_regs(&self) -> Option<chimera_core::boot::UsbRegs> {
        None
    }
    type Files = MemStore;
    fn files(&mut self) -> Option<&mut MemStore> {
        Some(self.card)
    }
    fn rm_source(&mut self, stem: Stem, out: &mut dyn std::fmt::Write) -> Option<std::fmt::Result> {
        Some(rm_source(stem, self.ui, self.card, out))
    }
}

struct Host(Vec<u8>);

impl Out for Host {
    fn put(&mut self, bytes: &[u8]) -> Result<(), Stalled> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
    fn recv(&mut self, _: u32) -> Option<u8> {
        None
    }
    fn now(&self) -> chimera_hal::Ms {
        chimera_hal::Ms(0)
    }
}

/// A plain source of `frames` at 24 kHz.
fn source(seed: u8, frames: u32) -> (SourceHead, Vec<u8>) {
    let data: Vec<u8> = (0..3 * frames.div_ceil(2) as usize)
        .map(|at| (at as u32).wrapping_mul(37).wrapping_add(u32::from(seed)) as u8)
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
        period_q16: 91 << 16,
        name: SoundName::new("RM").unwrap(),
    };
    (head, data)
}

struct Rig {
    ui: Box<UiState>,
    card: MemStore,
}

impl Rig {
    /// A UI on INIT and a card with `sources` written and sealed.
    fn new(sources: &[&(SourceHead, Vec<u8>)]) -> Rig {
        let mut store = MemStore::new(1);
        let mut card = Card::new();
        for (head, data) in sources {
            let wrote = card.run(&mut store, |card_store, ready| {
                write_source(card_store, ready, head, data)
            });
            wrote.unwrap().result.unwrap();
        }
        Rig {
            ui: Box::new(UiState::new()),
            card: store,
        }
    }

    fn console(&mut self, line: &str) -> String {
        let mut unit = Unitish {
            ui: &self.ui,
            card: &mut self.card,
            fb: vec![0u16; FB_SIZE].try_into().unwrap(),
        };
        let mut out = Host(Vec::new());
        let mut console = Console::new();
        for &byte in line.as_bytes().iter().chain(b"\n") {
            if let Some(req) = console.push(byte) {
                answer(req, &mut unit, &mut out).unwrap();
            }
        }
        String::from_utf8(out.0).unwrap()
    }

    fn on_card(&mut self, stem: Stem) -> bool {
        let vol = self.card.mount().unwrap();
        let mut found = false;
        self.card
            .list(vol, chimera_hal::store::Dir::Tapes, &mut |name, _| {
                found |= name == source_name(stem);
            })
            .unwrap();
        found
    }

    /// Program `program` heard on channel `channel`, counted from 0.
    #[cfg(feature = "midi-map")]
    fn program(&mut self, channel: u8, program: u8) {
        let change = Ctl::Program {
            bank: None,
            program: U7::new(program).unwrap(),
        };
        let heard = CtrlEvent::Ctl(Channel::new(channel).unwrap(), change);
        self.ui.hear_ccs(
            [(Port::Din, heard)].into_iter(),
            chimera_hal::Ms(1_000),
            true,
        );
    }

    /// Part `part` on TAPE's INIT, playing `head`'s source.
    fn plays(&mut self, part: PartId, head: &SourceHead) {
        self.ui.load_for_test(PartSource {
            part,
            from: PartFrom::Init(EngineType::Tape),
        });
        self.ui.project_mut().edit_part(part).sound.source = Some(head.sref.into());
    }
}

/// TAPE's INIT, playing `head`'s source if given.
fn tape_sound(head: Option<&SourceHead>) -> Sound {
    let mut sound = Sound::init(EngineType::Tape);
    sound.source = head.map(|head| head.sref.into());
    sound
}

fn parse_line(line: &[u8]) -> Result<Request, Refusal> {
    let mut console = Console::new();
    line.iter()
        .chain(b"\n")
        .find_map(|&byte| console.push(byte))
        .unwrap()
}

fn rm_line(stem: Stem) -> String {
    format!("rm /CHIMERA/TAPES/{:08X}.SRC", stem.get())
}

#[test]
fn an_unused_sealed_source_goes() {
    let src = source(1, 4_000);
    let stem = src.0.sref.stem();
    let mut rig = Rig::new(&[&src]);
    assert!(rig.on_card(stem));
    // Sealed: a plain delete refuses it.
    let vol = rig.card.mount().unwrap();
    assert_eq!(
        rig.card.delete(vol, source_name(stem)),
        Err(StoreError::ReadOnly)
    );
    assert_eq!(rig.console(&rm_line(stem)), "OK\n");
    assert!(!rig.on_card(stem));
    // Gone: a second rm says so.
    assert_eq!(rig.console(&rm_line(stem)), "ERR rm: not found\n");
}

#[test]
fn a_source_a_part_plays_stays() {
    let src = source(2, 4_000);
    let stem = src.0.sref.stem();
    let mut rig = Rig::new(&[&src]);
    rig.plays(PartId::ALL[3], &src.0);
    assert!(source_used(rig.ui.project(), stem));
    assert_eq!(
        rig.console(&rm_line(stem)),
        "ERR rm: the open project uses it\n"
    );
    assert!(rig.on_card(stem), "kept");
}

#[test]
fn a_source_the_pool_holds_stays() {
    let src = source(3, 4_000);
    let stem = src.0.sref.stem();
    let mut rig = Rig::new(&[&src]);
    let layout = SourceLayout::whole(src.0).unwrap();
    let mut held = vec![0; layout.held_len()];
    let at = write_descriptor(&layout, &mut held);
    held[at..].copy_from_slice(&src.1);
    rig.ui
        .project_mut()
        .source_store(src.0.sref, &held)
        .unwrap();
    // No Part plays it: the pool's hold alone keeps it.
    assert!(
        PartId::ALL
            .iter()
            .all(|&part| rig.ui.project().part(part).sound.source_ref().is_none())
    );
    assert_eq!(
        rig.console(&rm_line(stem)),
        "ERR rm: the open project uses it\n"
    );
    assert!(rig.on_card(stem));
}

/// The slot's Sound alone keeps it: no Part plays it and the pool doesn't
/// hold it.
#[test]
fn a_source_a_pool_sound_plays_stays() {
    let src = source(6, 4_000);
    let stem = src.0.sref.stem();
    let mut rig = Rig::new(&[&src]);
    let slot = SlotId::ALL[100];
    let sound = tape_sound(Some(&src.0));
    rig.ui.project_mut().pool_store(slot, &sound).unwrap();
    assert!(
        SourceId::ALL
            .iter()
            .all(|&id| rig.ui.project().pool().source(id).is_none())
    );
    assert_eq!(
        rig.console(&rm_line(stem)),
        "ERR rm: the open project uses it\n"
    );
    assert!(rig.on_card(stem));
    rig.ui.project_mut().pool_clear(slot).unwrap();
    assert_eq!(rig.console(&rm_line(stem)), "OK\n");
}

/// A program change keeps the edited Sound it leaves, to bring back
/// (ADR 0224). PURGE doesn't count that copy; `rm` does, until another
/// load of the Part drops it.
#[cfg(feature = "midi-map")]
#[test]
fn a_source_a_recall_copy_plays_stays_until_the_copy_goes() {
    let src = source(7, 4_000);
    let stem = src.0.sref.stem();
    let mut rig = Rig::new(&[&src]);
    let part = PartId::ALL[2];
    for slot in [SlotId::ALL[0], SlotId::ALL[1]] {
        let sound = tape_sound(None);
        rig.ui.project_mut().pool_store(slot, &sound).unwrap();
    }
    rig.ui.project_mut().edit_part(part).mix.channel = MidiChannel::new(3).unwrap();
    rig.ui.set_midi(MidiSettings::DEFAULT.with_program_in(true));
    rig.program(3, 0);
    rig.ui.project_mut().edit_part(part).sound.source = Some(src.0.sref.into());
    rig.program(3, 1);
    rig.ui.project_mut().purge_unused_sources(0);
    assert!(!source_used(rig.ui.project(), stem), "only the copy has it");
    assert_eq!(
        rig.console(&rm_line(stem)),
        "ERR rm: the open project uses it\n"
    );
    assert!(rig.on_card(stem));
    // Back, the Part plays it again; away, the copy holds it again.
    rig.program(3, 0);
    assert_eq!(
        rig.ui.project().part(part).sound.source_ref(),
        Some(src.0.sref)
    );
    rig.program(3, 1);
    assert_ne!(rig.console(&rm_line(stem)), "OK\n");
    // Any other load of the Part drops the copy.
    rig.ui.load_for_test(PartSource {
        part,
        from: PartFrom::Init(EngineType::Tape),
    });
    rig.ui.project_mut().purge_unused_sources(0);
    assert_eq!(rig.console(&rm_line(stem)), "OK\n");
}

/// The copy dropped by a load by hand stays dropped through the program
/// changes after it: `rm` before or after a clean one says OK, and the
/// first slot is its own Sound again, never an edit whose file is gone.
#[cfg(feature = "midi-map")]
#[test]
fn a_dropped_recall_copy_never_holds_or_brings_back_a_source() {
    for clean_first in [false, true] {
        let src = source(8, 4_000);
        let stem = src.0.sref.stem();
        let mut rig = Rig::new(&[&src]);
        let part = PartId::ALL[2];
        for slot in [SlotId::ALL[0], SlotId::ALL[1]] {
            let sound = tape_sound(None);
            rig.ui.project_mut().pool_store(slot, &sound).unwrap();
        }
        rig.ui.project_mut().edit_part(part).mix.channel = MidiChannel::new(3).unwrap();
        rig.ui.set_midi(MidiSettings::DEFAULT.with_program_in(true));
        rig.program(3, 0);
        rig.ui.project_mut().edit_part(part).sound.source = Some(src.0.sref.into());
        rig.program(3, 1);
        rig.ui.load_for_test(PartSource {
            part,
            from: PartFrom::Init(EngineType::Tape),
        });
        rig.ui.project_mut().purge_unused_sources(0);
        if clean_first {
            rig.program(3, 1);
        }
        assert_eq!(
            rig.console(&rm_line(stem)),
            "OK\n",
            "clean first: {clean_first}"
        );
        if !clean_first {
            rig.program(3, 1);
        }
        rig.program(3, 0);
        assert_eq!(rig.ui.project().part(part).sound.source_ref(), None);
    }
}

#[test]
fn another_source_goes_while_one_plays() {
    let (kept, gone) = (source(4, 4_000), source(5, 4_000));
    let mut rig = Rig::new(&[&kept, &gone]);
    rig.plays(PartId::ALL[0], &kept.0);
    assert_eq!(rig.console(&rm_line(gone.0.sref.stem())), "OK\n");
    assert!(rig.on_card(kept.0.sref.stem()));
    assert!(!rig.on_card(gone.0.sref.stem()));
}

#[test]
fn only_a_source_path_parses_as_one() {
    let stem = Stem::new(0x0BAD_F00D);
    assert_eq!(
        parse_line(b"rm /chimera/tapes/0badf00d.src"),
        Ok(Request::Rm(RmArg::Source(stem)))
    );
    for bad in [
        &b"rm /CHIMERA/TAPES/0BADF00D"[..],
        b"rm /CHIMERA/TAPES/0BADF00D.WAV",
        b"rm /CHIMERA/TAPES/BADF00D.SRC",
        b"rm /CHIMERA/TAPES/0BADF00DD.SRC",
        b"rm /CHIMERA/TAPES/0BADF0OD.SRC",
        b"rm /CHIMERA/TAPES/../SOUNDS/S0000001",
        b"rm /CHIMERA/TAPES/0BADF~1.SRC",
        b"rm TAPES/0BADF00D.SRC",
        b"rm /CHIMERA/TAPES/0BADF00D.SRC extra",
    ] {
        assert!(
            !matches!(parse_line(bad), Ok(Request::Rm(RmArg::Source(_)))),
            "{}",
            String::from_utf8_lossy(bad)
        );
    }
    let mut rig = Rig::new(&[]);
    let said = rig.console("rm /CHIMERA/TAPES/0BADF00D.WAV");
    assert!(said.starts_with("ERR rm takes "), "{said}");
    assert!(said.contains("/CHIMERA/TAPES/<CRC>.SRC"), "{said}");
}

#[test]
fn a_store_deletes_only_a_source_on_its_owners_word() {
    let mut store = MemStore::new(1);
    let vol = store.mount().unwrap();
    let not_a_source =
        chimera_hal::store::FileName::new(chimera_hal::store::Dir::Sounds, b"S0000001", b"A")
            .unwrap();
    assert_eq!(store.delete_source(vol, not_a_source), Err(StoreError::Io));
}
