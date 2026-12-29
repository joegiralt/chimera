// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! WAVE's FAMILY (the owner's glyph decisions, 2026-12-24): the waves in
//! families, FAMILY's OFF the tone's ON, WAVE walking the family order,
//! and the editor still seeing ON and WAVE.

mod common;
mod screen;

use chimera_core::addr::Tone;
use chimera_core::dsp::prism::params::Wave;
use chimera_core::params::EngineType;
use chimera_core::project::PartId;
use chimera_core::ui::UiState;
use chimera_core::ui::block_registry::PRISM_WAVE;
use chimera_core::ui::prism::family::{
    self, FAMILIES, Family, ORDER, WAVES, place, step_family, step_wave,
};
use chimera_core::ui::prism::{PrismCell, ToneSel};
use chimera_core::ui::view::{self, View};
use chimera_hal::{ButtonId, EncoderId};
use common::console_fake::{Fake, ask};
use screen::{Input, feed, load_init, page_def_id, stack_ui, tap};

const P1: PartId = PartId::ALL[0];

fn wave(code: u8) -> Wave {
    Wave::from_code(code).expect("a WAVE code")
}

const TRI: u8 = 8;
const SAW: u8 = 9;
const RING: u8 = 16;
const KEYS: u8 = 17;
const GLASS: u8 = 21;
const NOISE: u8 = 25;

#[test]
fn order_holds_every_wave_once() {
    let mut codes = ORDER.to_vec();
    codes.sort_unstable();
    let every: Vec<u8> = (0..u8::try_from(WAVES).unwrap()).collect();
    assert_eq!(codes, every);
    assert!(
        Wave::from_code(u8::try_from(WAVES).unwrap()).is_none(),
        "26 waves"
    );
    let names: Vec<_> = FAMILIES.iter().map(|family| family.name()).collect();
    assert_eq!(
        names,
        [
            "BASIC", "ALGO", "VOX", "BELL", "KEYS", "PLUCK", "HIT", "NOISE"
        ]
    );
}

#[test]
fn glass_is_bell_three_of_three() {
    assert_eq!(family::family(wave(GLASS)), Family::Bell);
    assert_eq!(place(wave(GLASS)), (3, 3));
    assert_eq!(place(wave(SAW)), (2, 5));
    assert_eq!(family::family(wave(KEYS)), Family::Keys);
}

#[test]
fn wave_stops_at_the_ends() {
    assert_eq!(step_wave(wave(SAW), -1), wave(TRI));
    assert_eq!(step_wave(wave(TRI), -1), wave(TRI));
    assert_eq!(step_wave(wave(NOISE), 1), wave(NOISE));
    assert_eq!(step_wave(wave(RING), 1).ident(), "RINGHI", "family order");
}

#[test]
fn family_off_turns_the_tone_off_and_back() {
    assert_eq!(step_family(true, wave(SAW), -1), (false, wave(SAW)));
    assert_eq!(step_family(false, wave(SAW), -1), (false, wave(SAW)));
    assert_eq!(step_family(false, wave(GLASS), 1), (true, wave(GLASS)));
    assert_eq!(step_family(false, wave(GLASS), 3), (true, wave(GLASS)));
}

#[test]
fn family_lands_on_its_first_wave() {
    assert_eq!(step_family(true, wave(GLASS), 1), (true, wave(KEYS)));
    assert_eq!(step_family(true, wave(GLASS), -1).1.ident(), "AH");
    assert_eq!(step_family(true, wave(NOISE), 1), (true, wave(NOISE)));
}

/// Part 1 on PRISM INIT, on WAVE.
fn on_wave() -> UiState {
    let mut ui = stack_ui();
    load_init(&mut ui, EngineType::Prism);
    tap(&mut ui, ButtonId::Edit);
    ui
}

fn tone_a(ui: &UiState) -> (bool, Wave) {
    let tone = ui.project().part(P1).sound.params.prism().tone(Tone::A);
    (tone.on, tone.wave)
}

#[test]
fn the_wave_page_turns_family_and_wave() {
    let mut ui = on_wave();
    let (on, saw) = tone_a(&ui);
    assert!(on, "A is on at INIT");
    let ctx = ui.slot_ctx_for_test();
    let def = &PRISM_WAVE;
    assert_eq!(page_def_id(&ui), def.id, "on WAVE");
    assert!(matches!(
        view::view(def, 0, &ctx),
        View::Prism {
            cell: PrismCell::Family,
            ..
        }
    ));
    feed(&mut ui, Input::turn(EncoderId::A, -1));
    assert_eq!(
        tone_a(&ui),
        (false, saw),
        "FAMILY's OFF: A off, its wave kept"
    );
    feed(&mut ui, Input::turn(EncoderId::A, 1));
    assert_eq!(tone_a(&ui), (true, saw), "back on its own wave");
    feed(&mut ui, Input::turn(EncoderId::A, 1));
    assert_eq!(tone_a(&ui).1.ident(), "W1", "ALGO's first");
    feed(&mut ui, Input::turn(EncoderId::B, 1));
    assert_eq!(tone_a(&ui).1.ident(), "W2", "WAVE walks the family");
}

#[test]
fn all_reads_the_blank_and_holds() {
    let mut ui = on_wave();
    for _ in 0..4 {
        feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
        feed(&mut ui, Input::release(ButtonId::Plus));
        feed(&mut ui, Input::release(ButtonId::Mix));
    }
    assert_eq!(ui.selected_tone(), ToneSel::All);
    let before = tone_a(&ui);
    feed(&mut ui, Input::turn(EncoderId::A, -1));
    feed(&mut ui, Input::turn(EncoderId::B, 1));
    assert_eq!(tone_a(&ui), before, "ALL moves no FAMILY or WAVE");
}

#[test]
fn the_editor_still_lists_on_and_wave() {
    let mut fake = Fake::new();
    screen::init_part_engine(&mut fake.ui, P1, EngineType::Prism);
    let pages = chimera_core::console::ed_pages(EngineType::Prism);
    let mut text = String::new();
    for page in 0..pages {
        text += &ask(&mut fake, &format!("ed describe PRISM {page}\n"));
    }
    for label in ["\"ON\"", "\"WAVE\""] {
        let count = text
            .lines()
            .filter(|line| line.starts_with("param ") && line.contains(label))
            .count();
        assert!(count >= 4, "{label}: a cell a tone, got {count}:\n{text}");
    }
}
