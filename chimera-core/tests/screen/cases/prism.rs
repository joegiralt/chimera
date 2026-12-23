// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
    // TONES HOME on PRISM INIT (PRISM plan Task 7): tone A's cells, the
    // chain bar TONES · FLT · AMP · MOD.
    ("prism_home", |ui| {
        load_init(ui, EngineType::Prism);
    }),
];
