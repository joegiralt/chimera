// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
    // VA's OSC1 and OSC2 pages: the chain bar says OSC1 / OSC2, not OSCILLATOR n.
    ("va_osc1", |ui| {
        stack_map(ui);
        load_init(ui, EngineType::Va);
        tap(ui, ButtonId::Edit);
    }),
    ("va_osc2", |ui| {
        stack_map(ui);
        load_init(ui, EngineType::Va);
        tap(ui, ButtonId::Edit);
        tap(ui, ButtonId::Edit);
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
];
