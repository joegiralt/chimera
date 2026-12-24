// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Copying a PRISM tone (PRISM pictures plan Task 6): MIX + MINUS / PLUS
//! steps at once; held 500 ms it carries the tone it left, and letting go
//! of MIX copies it onto the selected one.

mod common;
mod screen;

use chimera_core::addr::Tone;
use chimera_core::dsp::prism::params::PrismParams;
use chimera_core::params::{EngineType, ParamSnapshot};
use chimera_core::project::PartId;
use chimera_core::ui::UiState;
use chimera_core::ui::prism::ToneSel;
use chimera_core::ui::prism::hints::{CANCELS, TONE_HINT, copy_hint};
use chimera_core::ui::theme;
use chimera_hal::ButtonId;
use common::prism::bell_pad;
use screen::{Input, feed, load_init, stack_ui};

const P1: PartId = PartId::ALL[0];

/// Part 1 playing `sound`, on HOME, tone A selected.
fn playing(sound: ParamSnapshot) -> UiState {
    let mut ui = stack_ui();
    load_init(&mut ui, EngineType::Prism);
    let mut whole = (*ui.project().part(P1).sound).clone();
    whole.params = sound;
    **ui.project_mut().edit_part(P1).sound = whole;
    ui
}

fn prism(ui: &UiState) -> PrismParams {
    *ui.project().part(P1).sound.params.prism()
}

/// MIX + PLUS pressed at `at` ms, PLUS held to `until`, then let go of.
fn step_held(ui: &mut UiState, at: u32, until: u32) {
    feed(ui, Input::chord(ButtonId::Mix, ButtonId::Plus).at(at));
    feed(
        ui,
        Input::held(ButtonId::Mix)
            .and_held(ButtonId::Plus)
            .at(until),
    );
    feed(
        ui,
        Input::release(ButtonId::Plus)
            .and_held(ButtonId::Mix)
            .at(until + 10),
    );
}

/// Another MIX + PLUS tap while MIX stays down.
fn step(ui: &mut UiState, at: u32) {
    feed(ui, Input::chord(ButtonId::Mix, ButtonId::Plus).at(at));
    feed(
        ui,
        Input::release(ButtonId::Plus)
            .and_held(ButtonId::Mix)
            .at(at + 10),
    );
}

fn let_go(ui: &mut UiState, at: u32) {
    feed(ui, Input::release(ButtonId::Mix).at(at));
}

#[test]
fn short_press_only_steps() {
    let mut ui = playing(bell_pad());
    let was = prism(&ui);
    step_held(&mut ui, 0, 300);
    let_go(&mut ui, 400);
    assert_eq!(ui.selected_tone(), ToneSel::One(Tone::B));
    assert_eq!(prism(&ui), was, "nothing written");
}

#[test]
fn hold_then_release_copies() {
    let mut ui = playing(bell_pad());
    let was = prism(&ui);
    step_held(&mut ui, 0, 600);
    step(&mut ui, 700);
    assert_eq!(ui.selected_tone(), ToneSel::One(Tone::C));
    assert_eq!(prism(&ui), was, "nothing written before MIX goes");
    let_go(&mut ui, 800);
    let now = prism(&ui);
    assert_eq!(now.tone(Tone::C), was.tone(Tone::A));
    assert_eq!(now.mods(Tone::C), was.mods(Tone::A));
    assert_eq!(now.tone(Tone::B), was.tone(Tone::B), "B untouched");
    assert_eq!(ui.selected_tone(), ToneSel::One(Tone::C));
}

#[test]
fn copy_onto_an_off_tone_turns_it_on() {
    let mut sound = bell_pad();
    sound.prism_mut().unwrap().tone_mut(Tone::D).on = false;
    let mut ui = playing(sound);
    step_held(&mut ui, 0, 600);
    step(&mut ui, 700);
    step(&mut ui, 800);
    assert_eq!(ui.selected_tone(), ToneSel::One(Tone::D));
    let_go(&mut ui, 900);
    assert!(prism(&ui).tone(Tone::D).on);
    assert_eq!(prism(&ui).tone(Tone::D), prism(&ui).tone(Tone::A));
}

#[test]
fn carry_cancels_cleanly() {
    type Cancel = fn(&mut UiState);
    let cancels: [(&str, Cancel); 4] = [
        ("back on its source", |ui| {
            for at in [700, 800, 900] {
                step(ui, at); // B → C → D → A
            }
        }),
        ("another key", |ui| {
            feed(
                ui,
                Input::press(ButtonId::B1).and_held(ButtonId::Mix).at(700),
            );
        }),
        ("EDIT, a page change", |ui| {
            feed(
                ui,
                Input::press(ButtonId::Edit).and_held(ButtonId::Mix).at(700),
            );
        }),
        ("a Sound change", |ui| {
            let sound = &mut ui.project_mut().edit_part(P1).sound;
            sound.params.prism_mut().unwrap().tone_mut(Tone::C).level = 5;
        }),
    ];
    for (what, cancel) in cancels {
        let mut ui = playing(bell_pad());
        step_held(&mut ui, 0, 600);
        cancel(&mut ui);
        let was = prism(&ui);
        let_go(&mut ui, 1000);
        assert_eq!(prism(&ui), was, "{what}: nothing written");
    }
}

#[test]
fn nothing_arms_on_all() {
    let mut ui = playing(bell_pad());
    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Minus));
    feed(
        &mut ui,
        Input::release(ButtonId::Minus).and_held(ButtonId::Mix),
    );
    let_go(&mut ui, 50);
    assert_eq!(ui.selected_tone(), ToneSel::All);
    let was = prism(&ui);
    step_held(&mut ui, 100, 900);
    assert_eq!(ui.selected_tone(), ToneSel::One(Tone::A));
    step(&mut ui, 1000);
    let_go(&mut ui, 1100);
    assert_eq!(prism(&ui), was, "a step off ALL carries nothing");
}

#[test]
fn every_tone_cell_shows_the_copy_hint() {
    let mut ui = playing(bell_pad());
    assert_eq!(ui.focus_hint_for_test(), TONE_HINT);
    step_held(&mut ui, 0, 600);
    assert_eq!(ui.focus_hint_for_test(), copy_hint(Tone::A, Tone::B));
    for focus in 0..6 {
        ui.focus_for_test(focus);
        assert_eq!(
            ui.focus_hint_for_test(),
            copy_hint(Tone::A, Tone::B),
            "{focus}"
        );
    }
    assert_eq!(copy_hint(Tone::A, Tone::A), CANCELS);
}

#[test]
fn copy_hints_fit() {
    let width = chimera_core::ui::hint::width;
    assert!(width(TONE_HINT) <= theme::CONTENT_W);
    for from in Tone::ALL {
        for to in Tone::ALL {
            assert!(
                width(copy_hint(from, to)) <= theme::CONTENT_W,
                "{from:?} {to:?}"
            );
        }
    }
}
