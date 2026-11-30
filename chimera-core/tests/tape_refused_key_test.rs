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
use chimera_hal::ButtonId;
use common::InstRig;
use screen::*;

fn toast(ui: &mut UiState) -> Option<String> {
    match ui.step_toast(0) {
        ToastStep::Show(line) => Some(line.as_str().into()),
        ToastStep::Idle | ToastStep::Ended => None,
    }
}

#[test]
fn a_key_on_a_tape_part_with_no_source_says_why() {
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
    assert_eq!(ui.active_part, PartId::ALL[0]);
    ui.update(UiTick::for_test());
    assert_eq!(toast(&mut ui), None);

    rig.note_on(0, 60);
    ui.update(UiTick::for_test());
    assert_eq!(toast(&mut ui).as_deref(), Some(PICK));
    // Any key takes it down; the same refusal isn't said twice.
    feed(&mut ui, Input::press(ButtonId::Plus));
    ui.update(UiTick::for_test());
    assert_eq!(toast(&mut ui), None);

    // Another Part's key, and ORBIT's on this one: not the key played here.
    rig.note_on(1, 60);
    let orbit = NoteEvent {
        channel: MidiChannel::new(0).unwrap(),
        note: MidiNote::new(72).unwrap(),
        kind: NoteKind::On(Velocity::DEFAULT),
    };
    let ring = chimera_core::orbit::RingIdx::new(0).unwrap();
    rig.inst
        .handle_from(orbit, &rig.shared, NoteOrigin::Orbit(ring));
    ui.update(UiTick::for_test());
    assert_eq!(toast(&mut ui), None);
}

#[test]
fn the_silent_toasts_fit() {
    for words in [PICK, LOAD] {
        assert!(!words.is_empty() && toast_fits(words), "{words}");
        assert_eq!(chimera_core::project::Line::new(words).as_str(), words);
    }
}
