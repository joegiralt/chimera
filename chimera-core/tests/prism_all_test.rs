// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM's ALL (PRISM pictures plan Task 5, ADR 0417): one knob moves
//! every tone that is on by the same steps, stopping at the first tone's
//! end, so the tones keep their differences.

mod common;
mod screen;

use chimera_core::addr::{BlockRead, BlockRef, Tone};
use chimera_core::block::ParamId;
use chimera_core::dsp::prism::params::ToneParams;
use chimera_core::params::{EngineType, ParamSnapshot};
use chimera_core::project::PartId;
use chimera_core::ui::UiState;
use chimera_core::ui::block_def::Half;
use chimera_core::ui::prism::ToneSel;
use chimera_core::ui::prism::all::bars;
use chimera_core::ui::prism::hints::ALL_HINT;
use chimera_core::ui::theme;
use chimera_hal::{ButtonId, EncoderId};
use common::prism::bell_pad;
use screen::{Input, feed, load_init, stack_ui, tap};

const P1: PartId = PartId::ALL[0];
/// FILTER's cells: F.MODE, CUTOFF, RESO, F.KEYF, F.VEL, F.ENV.
const CUTOFF_CELL: usize = 1;
const RESO_CELL: usize = 2;

fn mix(ui: &mut UiState, button: ButtonId) {
    feed(ui, Input::chord(ButtonId::Mix, button));
    feed(ui, Input::release(button));
    feed(ui, Input::release(ButtonId::Mix));
}

/// Part 1 playing `sound`, on TONES' page `page` (0 HOME, 3 FILTER), ALL
/// selected.
fn on_all(sound: ParamSnapshot, page: usize) -> UiState {
    let mut ui = stack_ui();
    load_init(&mut ui, EngineType::Prism);
    let mut whole = (*ui.project().part(P1).sound).clone();
    whole.params = sound;
    **ui.project_mut().edit_part(P1).sound = whole;
    for _ in 0..page {
        tap(&mut ui, ButtonId::Edit);
    }
    mix(&mut ui, ButtonId::Minus); // A back round to ALL
    assert_eq!(
        ui.selected_tone(),
        ToneSel::All,
        "MIX + MINUS from A is ALL"
    );
    ui
}

fn value(ui: &UiState, tone: Tone, id: ParamId) -> f32 {
    let sound = &ui.project().part(P1).sound.params;
    sound.block(BlockRef::PrismTone(tone)).unwrap().get(id)
}

fn values(ui: &UiState, id: ParamId) -> [f32; 4] {
    Tone::ALL.map(|tone| value(ui, tone, id))
}

/// A bell pad with D off and A, B, C's RESO at 10, 13 and 16.
fn three_on() -> ParamSnapshot {
    let mut sound = bell_pad();
    let prism = sound.prism_mut().unwrap();
    prism.tone_mut(Tone::D).on = false;
    for (tone, reso) in [(Tone::A, 10), (Tone::B, 13), (Tone::C, 16)] {
        prism.tone_mut(tone).reso = reso;
    }
    sound
}

#[test]
fn all_shifts_every_on_tone_alike() {
    let mut ui = on_all(three_on(), 3);
    let cutoffs = values(&ui, ToneParams::CUTOFF);
    feed(&mut ui, Input::turn(EncoderId::C, 5));
    assert_eq!(values(&ui, ToneParams::RESO), [15.0, 18.0, 21.0, 0.0]);
    assert_eq!(ui.cell_text_for_test(RESO_CELL).as_str(), "+5");
    feed(&mut ui, Input::turn(EncoderId::B, -2));
    let now = values(&ui, ToneParams::CUTOFF);
    let ratio = now[0] / cutoffs[0];
    assert!(ratio < 1.0, "CUTOFF down");
    for tone in [Tone::B, Tone::C] {
        let at = tone.index();
        assert!(
            (now[at] / cutoffs[at] - ratio).abs() < 1e-4,
            "{tone:?} moves as A does"
        );
    }
    assert_eq!(now[3], cutoffs[3], "D is off: untouched");
    assert_eq!(ui.cell_text_for_test(CUTOFF_CELL).as_str(), "-2");
}

#[test]
fn all_stops_at_the_first_end_and_keeps_differences() {
    let mut sound = three_on();
    sound.prism_mut().unwrap().tone_mut(Tone::B).reso = 98;
    let mut ui = on_all(sound, 3);
    let was = values(&ui, ToneParams::RESO);
    feed(&mut ui, Input::turn(EncoderId::C, 5));
    assert_eq!(values(&ui, ToneParams::RESO), [12.0, 100.0, 18.0, 0.0]);
    assert_eq!(ui.cell_text_for_test(RESO_CELL).as_str(), "+2");
    feed(&mut ui, Input::turn(EncoderId::C, -7));
    feed(&mut ui, Input::turn(EncoderId::C, 5));
    assert_eq!(values(&ui, ToneParams::RESO), was, "back where they were");
    assert_eq!(ui.cell_text_for_test(RESO_CELL).as_str(), "+0");
}

#[test]
fn all_with_no_tone_on_is_inert() {
    let mut sound = bell_pad();
    for tone in Tone::ALL {
        sound.prism_mut().unwrap().tone_mut(tone).on = false;
    }
    let mut ui = on_all(sound.clone(), 3);
    for cell in 0..6 {
        assert_eq!(ui.cell_text_for_test(cell).as_str(), "--", "{cell}");
    }
    feed(&mut ui, Input::turn(EncoderId::C, 5));
    assert_eq!(
        *ui.project().part(P1).sound.params.prism(),
        *sound.prism(),
        "nothing written"
    );
    assert!(
        bars(&sound, Half::Tone, ToneParams::RESO)
            .iter()
            .all(Option::is_none)
    );
}

#[test]
fn all_with_one_tone_is_that_tone() {
    let mut sound = bell_pad();
    for tone in [Tone::B, Tone::C, Tone::D] {
        sound.prism_mut().unwrap().tone_mut(tone).on = false;
    }
    let mut ui = on_all(sound, 0);
    // HOME: TONE, WAVE, LEVEL (A's 60).
    feed(&mut ui, Input::turn(EncoderId::C, -10));
    assert_eq!(value(&ui, Tone::A, ToneParams::LEVEL), 50.0);
    assert_eq!(ui.cell_text_for_test(2).as_str(), "-10");
}

#[test]
fn wave_and_mode_read_a_dash() {
    let mut ui = on_all(bell_pad(), 0);
    assert_eq!(ui.cell_text_for_test(0).as_str(), "ALL", "TONE");
    assert_eq!(ui.cell_text_for_test(1).as_str(), "--", "WAVE");
    let waves = values(&ui, ToneParams::WAVE);
    feed(&mut ui, Input::turn(EncoderId::B, 3));
    assert_eq!(values(&ui, ToneParams::WAVE), waves, "WAVE ignores turns");
    for _ in 0..3 {
        tap(&mut ui, ButtonId::Edit);
    }
    assert_eq!(ui.cell_text_for_test(0).as_str(), "--", "F.MODE");
}

#[test]
fn shift_resets_on_a_page_change() {
    let mut ui = on_all(three_on(), 3);
    feed(&mut ui, Input::turn(EncoderId::C, 4));
    assert_eq!(ui.cell_text_for_test(RESO_CELL).as_str(), "+4");
    // Round TONES' nine pages, back to FILTER.
    for _ in 0..9 {
        tap(&mut ui, ButtonId::Edit);
    }
    assert_eq!(ui.selected_tone(), ToneSel::All);
    assert_eq!(ui.cell_text_for_test(RESO_CELL).as_str(), "+0");
}

#[test]
fn all_hint_fits() {
    assert!(chimera_core::ui::hint::width(ALL_HINT) <= theme::CONTENT_W);
    let ui = on_all(three_on(), 3);
    assert_eq!(ui.focus_hint_for_test(), ALL_HINT);
}

#[test]
fn bars_follow_the_tones() {
    let mut sound = bell_pad();
    let prism = sound.prism_mut().unwrap();
    for (tone, reso) in [(Tone::A, 0), (Tone::B, 50), (Tone::C, 70), (Tone::D, 100)] {
        prism.tone_mut(tone).reso = reso;
    }
    let widths = |sound: &ParamSnapshot| -> Vec<(Tone, i32)> {
        bars(sound, Half::Tone, ToneParams::RESO)
            .into_iter()
            .flatten()
            .collect()
    };
    assert_eq!(
        widths(&sound),
        [(Tone::A, 1), (Tone::B, 8), (Tone::C, 11), (Tone::D, 15)]
    );
    sound.prism_mut().unwrap().tone_mut(Tone::B).on = false;
    assert_eq!(widths(&sound), [(Tone::A, 1), (Tone::C, 11), (Tone::D, 15)]);
    assert!(
        bars(&sound, Half::Tone, ToneParams::WAVE)
            .iter()
            .all(Option::is_none),
        "a choice has no bars"
    );
}

#[test]
fn shift_resets_when_the_sound_changes_under_it() {
    let mut ui = on_all(three_on(), 3);
    feed(&mut ui, Input::turn(EncoderId::C, 2));
    feed(&mut ui, Input::release(ButtonId::B1));
    feed(&mut ui, Input::turn(EncoderId::C, 2));
    feed(&mut ui, Input::release(ButtonId::B1));
    assert_eq!(
        ui.cell_text_for_test(RESO_CELL).as_str(),
        "+4",
        "ALL's own writes keep it"
    );
    // A program change or a library load: another Sound in the Part.
    let mut whole = (*ui.project().part(P1).sound).clone();
    whole.params = three_on();
    **ui.project_mut().edit_part(P1).sound = whole;
    feed(&mut ui, Input::release(ButtonId::B1));
    assert_eq!(ui.selected_tone(), ToneSel::All);
    assert_eq!(ui.cell_text_for_test(RESO_CELL).as_str(), "+0");
}
