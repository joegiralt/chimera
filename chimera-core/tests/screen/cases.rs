// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

mod algo;
mod drum;
mod filter;
mod large;
mod library;
mod matrix;
mod midi_map;
mod mixer;
mod modal;
mod orbit;
mod prism;
mod prism_wave_pitch;
mod rows;
mod settings;
mod tape;
mod va;
mod voice;

const AREAS: &[&[ScreenCase]] = &[
    algo::CASES,
    filter::CASES,
    rows::CASES,
    voice::CASES,
    va::CASES,
    tape::CASES,
    modal::CASES,
    mixer::CASES,
    matrix::CASES,
    library::CASES,
    settings::CASES,
    orbit::CASES,
    large::CASES,
    midi_map::CASES,
    drum::CASES,
    prism::CASES,
    prism_wave_pitch::CASES,
];

/// Every screen case, area by area.
pub fn cases() -> impl Iterator<Item = &'static ScreenCase> {
    AREAS.iter().copied().flatten()
}
