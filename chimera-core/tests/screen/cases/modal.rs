// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
    ("modal_exc", |ui| load_init(ui, EngineType::Modal)), // PLUCK: EXCITE, COLOR
    ("modal_exc_bank", |ui| {
        load_init(ui, EngineType::Modal);
        plus(ui, 1); // RES
        feed(ui, Input::turn(EncoderId::A, 1)); // MODEL → BANK
        feed(ui, Input::press(ButtonId::Minus)); // STRIKE: EXCITE, BURST
    }),
    ("modal_exc_bowed", |ui| {
        load_init(ui, EngineType::Modal);
        plus(ui, 1); // RES
        feed(ui, Input::turn(EncoderId::A, 2)); // MODEL → BOWED
        feed(ui, Input::press(ButtonId::Minus)); // BOW: FORCE, SPEED
    }),
    ("modal_home", |ui| {
        load_init(ui, EngineType::Modal);
        plus(ui, 1); // EXC · RES
    }),
    ("modal_mdl2_symp", |ui| {
        load_init(ui, EngineType::Modal);
        plus(ui, 1); // RES
        feed(ui, Input::turn(EncoderId::A, 3)); // MODEL → SYMP
        feed(ui, Input::press(ButtonId::Edit)); // MDL2
    }),
    ("modal_home_bowed", |ui| {
        load_init(ui, EngineType::Modal);
        plus(ui, 1); // RES
        feed(ui, Input::turn(EncoderId::A, 2)); // MODEL → BOWED: STRUCT dims
    }),
    ("modal_amp", |ui| {
        load_init(ui, EngineType::Modal);
        plus(ui, 3); // EXC · RES · FLT · AMP
    }),
];
