// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
    ("mod_matrix", mod_matrix),
    ("mod_matrix_wide", |ui| {
        mod_matrix(ui);
        // FLT › FX's INPUT, and SOFT's TONE, LEVEL and MIX: eight columns.
        for _ in 0..2 {
            feed(ui, Input::press(ButtonId::Minus)); // → FLT
        }
        feed(ui, Input::turn(EncoderId::B, 1)); // FX SOFT
        feed(ui, Input::press(ButtonId::Edit));
        feed(ui, Input::press(ButtonId::Edit)); // FLT › FX
        for enc in [EncoderId::A, EncoderId::C, EncoderId::D, EncoderId::E] {
            feed(ui, Input::turn(enc, 1));
            prime(ui);
        }
        plus(ui, 2);
        to_matrix(ui);
        feed(ui, Input::turn(EncoderId::B, 5)); // col 5: scrolled one, `<` and `>`
        feed(ui, Input::turn(EncoderId::A, 3)); // LFO1 → VELO
        feed(ui, Input::turn(EncoderId::E, -127));
    }),
    // ALGO's twelve rows: OP5 → FREQ routed, the cursor on OP5's X cell
    // under INPUT's primed column, its hint (filter-types spec § 7).
    ("mod_matrix_algo_taps", |ui| {
        init_part(ui, PartId::ALL[0]);
        plus(ui, 2); // FLT
        feed(ui, Input::press(ButtonId::Edit));
        feed(ui, Input::press(ButtonId::Edit)); // FLT › FX
        feed(ui, Input::turn(EncoderId::A, 1)); // INPUT
        prime(ui);
        plus(ui, 2);
        to_matrix(ui);
        feed(ui, Input::turn(EncoderId::A, 11)); // OP5
        feed(ui, Input::turn(EncoderId::E, 40)); // OP5 → FREQ
        feed(ui, Input::turn(EncoderId::B, 4)); // INPUT's column: an X cell
    }),
    // MODAL's eleven rows and the four fixed columns.
    ("mod_matrix_modal", |ui| {
        load_init(ui, EngineType::Modal);
        to_matrix_on(ui, EngineType::Modal);
        feed(ui, Input::turn(EncoderId::E, 30)); // ENV 1 → FREQ
    }),
    ("algo_alg_morph_dimmed", |ui| {
        init_part(ui, PartId::ALL[0]);
        feed(ui, Input::turn(EncoderId::B, -8)); // ALG B = T1 = ALG A
        feed(ui, Input::turn(EncoderId::C, 1)); // MORPH focused, dimmed
    }),
    // ENV1 → MORPH primed while it was live; then ALG B = ALG A (private #188).
    ("mod_matrix_morph_inert", |ui| {
        init_part(ui, PartId::ALL[0]);
        feed(ui, Input::turn(EncoderId::C, 1));
        prime(ui);
        plus(ui, 4);
        to_matrix(ui);
        feed(ui, Input::turn(EncoderId::B, 4)); // past the fixed four to MORPH
        feed(ui, Input::turn(EncoderId::E, 60));
        for _ in 0..4 {
            feed(ui, Input::press(ButtonId::Minus));
        }
        feed(ui, Input::turn(EncoderId::B, -8));
        plus(ui, 4);
    }),
];
