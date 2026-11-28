// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
    // TEXT SIZE LARGE (ADR 0154): each its NORMAL case's screen, the
    // cells, the focus label, the hint and the lists a size up where each
    // fits.
    ("large_engine_algo", |ui| {
        init_part(ui, PartId::ALL[0]);
        feed(ui, Input::turn(EncoderId::A, 2));
        large(ui);
    }),
    ("large_algo_level", |ui| {
        init_part(ui, PartId::ALL[0]);
        to_level_page(ui);
        feed(ui, Input::turn(EncoderId::B, 60));
        large(ui);
    }),
    ("large_bigviz_filter", |ui| {
        plus(ui, 3);
        feed(ui, Input::turn(EncoderId::C, 80));
        feed(ui, Input::turn(EncoderId::B, -60));
        large(ui);
    }),
    ("large_modal_amp", |ui| {
        load_init(ui, EngineType::Modal);
        plus(ui, 3);
        large(ui);
    }),
    // VA's NOISE page (ADR 0197): EDIT three times from VA; then LEVEL
    // up, its level bar in the band; then KIND on DIGITAL.
    ("va_noise", |ui| {
        load_init(ui, EngineType::Va);
        for _ in 0..3 {
            tap(ui, ButtonId::Edit);
        }
    }),
    ("va_noise_level", |ui| {
        load_init(ui, EngineType::Va);
        for _ in 0..3 {
            tap(ui, ButtonId::Edit);
        }
        feed(ui, Input::turn(EncoderId::B, 60));
    }),
    ("va_noise_digital", |ui| {
        load_init(ui, EngineType::Va);
        for _ in 0..3 {
            tap(ui, ButtonId::Edit);
        }
        feed(ui, Input::turn(EncoderId::A, 3));
    }),
    ("large_va_drive", |ui| {
        load_init(ui, EngineType::Va);
        plus(ui, 1);
        large(ui);
    }),
    ("large_mixer_sends", |ui| {
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::B1));
        feed(ui, Input::turn(EncoderId::C, 40));
        large(ui);
    }),
    ("large_settings_top", |ui| {
        tap(ui, ButtonId::Menu);
        large(ui);
    }),
    ("large_settings_personal", |ui| {
        to_leaf(ui, &["PERSONALIZE"]);
        large(ui);
    }),
    ("large_sound_browser", |ui| {
        let mut s = Sound::init(EngineType::Algo);
        s.name = chimera_core::name::Name::new("WARM BASS").unwrap();
        ui.project_mut().pool_store(SlotId::ALL[0], &s).unwrap();
        let mut s = Sound::init(EngineType::Modal);
        s.name = chimera_core::name::Name::new("GLASS PLUCK").unwrap();
        ui.project_mut().pool_store(SlotId::ALL[1], &s).unwrap();
        feed(ui, Input::chord(ButtonId::Edit, ButtonId::B1));
        feed(ui, Input::turn(EncoderId::A, 1));
        large(ui);
    }),
    // Long user names: the selected one takes its row whole at LARGE,
    // the other is cut with an ellipsis, one face down the column.
    ("large_sound_browser_long", |ui| {
        long_names(ui);
        large(ui);
    }),
    ("large_library_sounds", |ui| {
        library_tab(ui, lib_card(), |_| {});
        large(ui);
    }),
    // The leaf itself, SIZE turned from NORMAL to LARGE.
    ("large_settings_text_size", |ui| {
        to_leaf(ui, &["PERSONALIZE", "TEXT SIZE"]);
        feed(ui, Input::turn(EncoderId::A, 1));
    }),
];
