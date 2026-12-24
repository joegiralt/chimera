// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! WAVE and PITCH's pictures (PRISM glyphs), on the glyph design's seed
//! Sound: A a GLASS strike an octave up with a pitch bend, B a RING
//! 6 ct flat, C an AH 7 ct sharp with a slow bend, D off.

use super::*;
use chimera_core::addr::Tone;
use chimera_core::dsp::prism::params::Wave;

/// The design's seed Sound (`b-waves-sound.js` `seed()`), its WAVE and
/// PITCH cells.
fn seed(ui: &mut UiState) {
    load_init(ui, EngineType::Prism);
    let sound = &mut ui.project_mut().edit_part(PartId::ALL[0]).sound;
    let prism = sound.params.prism_mut().expect("a PRISM Sound");
    let tones = [
        (Tone::A, 21_u8, 112_u8, 12_i8, 0_i8, 4_u8),
        (Tone::B, 16, 96, 0, -6, 0),
        (Tone::C, 19, 88, 0, 7, 12),
    ];
    for (tone, wave, level, coarse, fine, random) in tones {
        let params = prism.tone_mut(tone);
        params.on = true;
        params.wave = Wave::from_code(wave).expect("a WAVE code");
        (params.level, params.coarse, params.fine, params.random) = (level, coarse, fine, random);
    }
    let bends = [
        (Tone::A, 60_i8, 36_u8, 15_i8, 54_u8, 40_u8, 30_i8),
        (Tone::C, -20, 70, 0, 80, 60, 10),
    ];
    for (tone, start, t1, mid, t2, t3, depth) in bends {
        let mods = prism.mods_mut(tone);
        (mods.pitch_start, mods.pitch_t1, mods.pitch_mid) = (start, t1, mid);
        (mods.pitch_t2, mods.pitch_t3, mods.pitch_depth) = (t2, t3, depth);
    }
}

/// MIX + PLUS `times`: the tone `times` after A (5 wraps through ALL).
fn pick(ui: &mut UiState, times: usize) {
    for _ in 0..times {
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
        feed(ui, Input::release(ButtonId::Plus));
        feed(ui, Input::release(ButtonId::Mix));
    }
}

/// TONES' page `page` down from HOME, tone `tone` picked, cell `focus`.
fn at(ui: &mut UiState, page: usize, tone: usize, focus: usize) {
    for _ in 0..page {
        tap(ui, ButtonId::Edit);
    }
    pick(ui, tone);
    ui.focus_for_test(focus);
}

pub const CASES: &[ScreenCase] = &[
    // WAVE on A, a GLASS strike: its tag, its fall in the 150 ms panel,
    // its partials on the ruler; WAVE focused, the scope lit.
    ("prism_wave_strike", |ui| {
        seed(ui);
        at(ui, 1, 0, 1);
    }),
    // WAVE on B, a RING loop: it holds through the panel, B/C beat.
    ("prism_wave_loop", |ui| {
        seed(ui);
        at(ui, 1, 1, 1);
    }),
    // WAVE on C, RAND focused: the ruler zoomed to ±100 ct, its halo and
    // two ghost traces.
    ("prism_wave_rand", |ui| {
        seed(ui);
        at(ui, 1, 2, 5);
    }),
    // WAVE on ALL, COARSE focused: outlines only.
    ("prism_wave_all", |ui| {
        seed(ui);
        at(ui, 1, 4, 2);
    }),
    // WAVE on D, a SAW two octaves down: ALGO's table, the scope at its
    // period; D NOISE would fill it.
    ("prism_wave_table", |ui| {
        seed(ui);
        let sound = &mut ui.project_mut().edit_part(PartId::ALL[0]).sound;
        let params = sound
            .params
            .prism_mut()
            .expect("a PRISM Sound")
            .tone_mut(Tone::D);
        (params.on, params.coarse) = (true, -24);
        at(ui, 1, 3, 1);
    }),
    // WAVE on D, NOISE.
    ("prism_wave_noise", |ui| {
        seed(ui);
        let sound = &mut ui.project_mut().edit_part(PartId::ALL[0]).sound;
        let params = sound
            .params
            .prism_mut()
            .expect("a PRISM Sound")
            .tone_mut(Tone::D);
        params.on = true;
        params.wave = Wave::from_code(25).expect("NOISE");
        at(ui, 1, 3, 1);
    }),
    // PITCH on A, T1 focused: its stage lit, its nodes, T3's ramp.
    ("prism_pitch", |ui| {
        seed(ui);
        at(ui, 2, 0, 1);
    }),
    // PITCH on ALL, T2 focused: each tone's outline and nodes.
    ("prism_pitch_all", |ui| {
        seed(ui);
        at(ui, 2, 4, 3);
    }),
    // PITCH on D, off: a dark dotted ray on the note.
    ("prism_pitch_off", |ui| {
        seed(ui);
        at(ui, 2, 3, 0);
    }),
];
