// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A TAPE key its source refuses says why (private #1078). `played`'s
//! statics are global: this binary's one test that steps the UI owns them.

mod common;
mod screen;

use chimera_core::hw::{CPU_HZ_REV_V, SampleBudget};
use chimera_core::instrument::NoteOrigin;
use chimera_core::note_queue::{NoteEvent, NoteKind};
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;
use chimera_core::project::PartId;
use chimera_core::ui::UiState;
use chimera_core::ui::animation::UiTick;
use chimera_core::ui::busy::{ToastStep, toast_fits};
use chimera_core::ui::notes::silent::{LOAD, PICK};
use chimera_core::{MidiChannel, MidiNote, Velocity};
use chimera_hal::{ButtonId, EncoderId};
use common::InstRig;
use screen::*;

fn toast(ui: &mut UiState) -> Option<String> {
    match ui.step_toast(0) {
        ToastStep::Show(line) => Some(line.as_str().into()),
        ToastStep::Idle | ToastStep::Ended => None,
    }
}

/// An instrument and a box, Parts 1 and 2 TAPE with no source, each Part on
/// its own channel.
fn rig() -> (InstRig, Box<UiState>) {
    let mut rig = InstRig::with_budget(SampleBudget::for_cpu(CPU_HZ_REV_V));
    let mut ui = Box::new(UiState::new());
    load_init(&mut ui, EngineType::Tape);
    for (part, shared) in rig.shared.parts.iter_mut().enumerate() {
        shared.mix.channel = MidiChannel::new(part as u8).unwrap();
    }
    for part in [0, 1] {
        *rig.shared.parts[part].params = Sound::init(EngineType::Tape).params;
        rig.shared.parts[part].source = None;
    }
    assert_eq!(ui.active_part, PartId::ALL[0], "Part 1 edited");
    (rig, ui)
}

/// A key on `channel`, then a UI pass.
fn key(rig: &mut InstRig, ui: &mut UiState, channel: u8) {
    rig.note_on(channel, 60);
    ui.update(UiTick::for_test());
}

/// What takes a toast down and moves no page: a turn.
fn turn(ui: &mut UiState) {
    feed(ui, Input::turn(EncoderId::B, 1));
    ui.update(UiTick::for_test());
    assert_eq!(toast(ui), None, "taken down");
}

/// `played` is the process's: one test steps the UI, a case after another.
#[test]
fn a_refused_key_says_why_once() {
    let (mut inst, mut ui) = rig();
    ui.update(UiTick::for_test());
    assert_eq!(toast(&mut ui), None);
    key(&mut inst, &mut ui, 0);
    assert_eq!(toast(&mut ui).as_deref(), Some(PICK));
    // A clip on the Part: taken down by a turn, it stays down.
    turn(&mut ui);
    for _ in 0..4 {
        key(&mut inst, &mut ui, 0);
        assert_eq!(toast(&mut ui), None, "said already");
    }
    // Another page, and it is news again.
    feed(&mut ui, Input::press(ButtonId::Plus));
    ui.update(UiTick::for_test());
    assert_eq!(toast(&mut ui), None, "taken down");
    key(&mut inst, &mut ui, 0);
    assert_eq!(toast(&mut ui).as_deref(), Some(PICK));
    turn(&mut ui);
    // Another reason is too.
    let missing = chimera_core::storage::SourceRef {
        crc: 7,
        frames: 6_000,
        rate: 24_000,
    };
    ui.project_mut().edit_part(PartId::ALL[0]).sound.source = Some(missing.into());
    key(&mut inst, &mut ui, 0);
    assert_eq!(toast(&mut ui).as_deref(), Some("SOURCE MISSING"));
    turn(&mut ui);
    // And the first, once it was something else.
    ui.project_mut().edit_part(PartId::ALL[0]).sound.source = None;
    ui.update(UiTick::for_test());
    key(&mut inst, &mut ui, 0);
    assert_eq!(toast(&mut ui).as_deref(), Some(PICK));

    // Another Part's key, and ORBIT's on this one: not the key played here.
    let (mut inst, mut ui) = rig();
    key(&mut inst, &mut ui, 1);
    assert_eq!(toast(&mut ui), None);
    let orbit = NoteEvent {
        channel: MidiChannel::new(0).unwrap(),
        note: MidiNote::new(72).unwrap(),
        kind: NoteKind::On(Velocity::DEFAULT),
    };
    let ring = chimera_core::orbit::RingIdx::new(0).unwrap();
    inst.inst
        .handle_from(orbit, &inst.shared, NoteOrigin::Orbit(ring));
    ui.update(UiTick::for_test());
    assert_eq!(toast(&mut ui), None);

    // Parts 1 and 2 layered on channel 1: the edited Part is named by its
    // channel, whichever refused last.
    inst.shared.parts[1].mix.channel = MidiChannel::new(0).unwrap();
    ui.project_mut().edit_part(PartId::ALL[1]).mix.channel = MidiChannel::new(0).unwrap();
    key(&mut inst, &mut ui, 0);
    assert_eq!(toast(&mut ui).as_deref(), Some(PICK));

    // An MPE zone's member channel plays its master's Part.
    let (mut inst, mut ui) = rig();
    inst.shared.mpe = chimera_core::mpe::Zones::OFF.with_lower(3);
    key(&mut inst, &mut ui, 2);
    assert_eq!(toast(&mut ui).as_deref(), Some(PICK));

    // A toast up keeps its place; gone, the next key speaks.
    let (mut inst, mut ui) = rig();
    ui.show_boot_fault("CARD NEEDS A CHECK");
    key(&mut inst, &mut ui, 0);
    assert_eq!(toast(&mut ui).as_deref(), Some("CARD NEEDS A CHECK"));
    turn(&mut ui);
    key(&mut inst, &mut ui, 0);
    assert_eq!(toast(&mut ui).as_deref(), Some(PICK));
}

#[test]
fn the_silent_toasts_fit() {
    use chimera_core::project::arena::{ARENA_BYTES, Cost};
    let all = Cost::of(ARENA_BYTES);
    let wont = chimera_core::ui::source_cell::wont_fit_words(all, all);
    assert!(toast_fits(wont.as_str()), "{}", wont.as_str());
    for words in [PICK, LOAD] {
        assert!(toast_fits(words), "{words}");
        assert_eq!(
            chimera_core::project::Line::new(words).as_str(),
            words,
            "cut"
        );
    }
}
