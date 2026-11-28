// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
    ("mixer_part", |ui| {
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::B1));
        feed(ui, Input::press(ButtonId::Minus)); // SENDS → PART
        feed(ui, Input::turn(EncoderId::D, -8));
    }),
    // PRT › VOICES: a cap of 4, a reserve of 2 (ADR 0281).
    ("mixer_part_voices", |ui| {
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::B1));
        feed(ui, Input::press(ButtonId::Minus)); // SENDS → PART
        feed(ui, Input::press(ButtonId::Edit)); // PART → VOICES
        feed(ui, Input::turn(EncoderId::B, 4));
        feed(ui, Input::turn(EncoderId::C, 2));
    }),
    ("mixer_sends", |ui| {
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::B1));
        feed(ui, Input::turn(EncoderId::C, 40));
    }),
    // The chorus's FLANGER moiré and PHASER ray gun (ADR 0324), MODE in focus.
    ("mixer_fx_chorus_flanger", |ui| {
        to_fx(ui, CHO);
        feed(ui, Input::turn(EncoderId::A, 3)); // MODE I → FLANGER
    }),
    ("mixer_fx_chorus_phaser", |ui| {
        to_fx(ui, CHO);
        feed(ui, Input::turn(EncoderId::A, 4)); // MODE I → PHASER
    }),
    ("mixer_fx_delay", |ui| to_fx(ui, DLY)),
    ("mixer_fx_reverb", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::E, 40)); // SMEAR
    }),
    ("mixer_fx_reverb_more", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::press(ButtonId::Edit)); // REV › MORE
        feed(ui, Input::turn(EncoderId::D, 20)); // RATE
    }),
    // HALL at SIZE 0: the SIZE cell reads PLATE (reverb TYPEs T10).
    ("mixer_fx_reverb_hall", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::A, 2)); // TYPE → HALL
        feed(ui, Input::turn(EncoderId::B, -128)); // SIZE 0: PLATE
    }),
    ("mixer_fx_reverb_hall_more", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::A, 2)); // TYPE → HALL
        feed(ui, Input::press(ButtonId::Edit)); // REV › MORE
        feed(ui, Input::turn(EncoderId::B, 20)); // DAMP
    }),
    // REV › MORE 2: HALL's DENSITY alone (ADR 0095 § HALL, as built).
    ("mixer_fx_reverb_hall_more2", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::A, 2)); // TYPE → HALL
        feed(ui, Input::press(ButtonId::Edit)); // REV › MORE
        feed(ui, Input::press(ButtonId::Edit)); // REV › DUCK
        feed(ui, Input::press(ButtonId::Edit)); // REV › MORE 2
        feed(ui, Input::turn(EncoderId::A, 20)); // DENSITY
    }),
    // REV › DUCK (ADR 0295): AMOUNT 64, RELEASE as set.
    ("mixer_fx_reverb_duck", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::press(ButtonId::Edit)); // REV › MORE
        feed(ui, Input::press(ButtonId::Edit)); // REV › DUCK
        feed(ui, Input::turn(EncoderId::A, 64)); // AMOUNT
    }),
    ("mixer_fx_reverb_gate", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::A, 4)); // TYPE → GATE
        feed(ui, Input::turn(EncoderId::C, 10)); // TAIL
    }),
    ("mixer_fx_reverb_gate_more", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::A, 4)); // TYPE → GATE
        feed(ui, Input::press(ButtonId::Edit)); // REV › MORE
        feed(ui, Input::turn(EncoderId::B, 20)); // SHAPE
    }),
    // SYNC TIME, then LENGTH a note up: 1/8 (reverb TYPEs T12).
    ("mixer_fx_reverb_gate_sync", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::A, 4)); // TYPE → GATE
        feed(ui, Input::press(ButtonId::Edit)); // REV › MORE
        feed(ui, Input::turn(EncoderId::E, 1)); // SYNC TIME: LENGTH 1/16D
        feed(ui, Input::press(ButtonId::Edit)); // REV › DUCK
        feed(ui, Input::press(ButtonId::Edit)); // back to REV
        feed(ui, Input::turn(EncoderId::B, 1)); // LENGTH 1/8
    }),
    // BLOOM: SWELL first, and MORE's two empty cells (reverb TYPEs T11).
    ("mixer_fx_reverb_bloom", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::A, 3)); // TYPE → BLOOM
        feed(ui, Input::turn(EncoderId::B, -10)); // SWELL
    }),
    ("mixer_fx_reverb_bloom_more", |ui| {
        to_fx(ui, REV);
        feed(ui, Input::turn(EncoderId::A, 3)); // TYPE → BLOOM
        feed(ui, Input::press(ButtonId::Edit)); // REV › MORE
        feed(ui, Input::turn(EncoderId::A, 20)); // PRE-DLY
    }),
    ("mixer_fx_delay_char", |ui| {
        to_fx(ui, DLY);
        feed(ui, Input::press(ButtonId::Edit)); // DLY › CHAR
        feed(ui, Input::turn(EncoderId::A, 20)); // WOW
    }),
    // GRAIN (ADR 0202): DLY with TYPE GRAIN, then DLY › GRAIN.
    ("mixer_fx_delay_grain", |ui| {
        to_fx(ui, DLY);
        feed(ui, Input::turn(EncoderId::A, 1)); // TYPE → GRAIN
    }),
    ("mixer_fx_delay_grain_page", |ui| {
        to_fx(ui, DLY);
        feed(ui, Input::turn(EncoderId::A, 1)); // TYPE → GRAIN
        feed(ui, Input::press(ButtonId::Edit)); // DLY › CHAR
        feed(ui, Input::press(ButtonId::Edit)); // DLY › GRAIN
        feed(ui, Input::turn(EncoderId::C, 12)); // PITCH +12
    }),
    // Bank 2 closed: TYPE reads UPDATE (GRAIN plays as TAPE).
    ("mixer_fx_delay_grain_needs_update", |ui| {
        ui.set_bank2(chimera_core::bank2::Bank2Status::Empty);
        to_fx(ui, DLY);
        feed(ui, Input::turn(EncoderId::A, 1)); // TYPE → GRAIN
    }),
    // SYNC (ADR 0302): MIX + turn on TIME, which then reads its note.
    ("mixer_fx_delay_sync", |ui| {
        to_fx(ui, DLY);
        feed(ui, Input::held(ButtonId::Mix).and_turn(EncoderId::B, 1));
        feed(ui, Input::release(ButtonId::Mix));
    }),
    #[cfg(feature = "master-tape")]
    ("mixer_tape", |ui| {
        to_fx(ui, TAPE);
        feed(ui, Input::turn(EncoderId::A, 40)); // DRIVE
    }),
    ("mixer_master", |ui| {
        to_fx(ui, MST);
        feed(ui, Input::turn(EncoderId::B, 4)); // RATIO 4:1: the curve bends
    }),
    ("mixer_master_level", |ui| {
        to_fx(ui, MST);
        feed(ui, Input::press(ButtonId::Edit)); // MST › LEVEL
    }),
    // KEY at LOW (ADR 0303): named under the curve, its hint over it.
    ("mixer_master_key", |ui| {
        to_fx(ui, MST);
        feed(ui, Input::turn(EncoderId::B, 6)); // RATIO 10:1
        feed(ui, Input::turn(EncoderId::E, 1)); // KEY LOW
    }),
    // Part 1 on P2: the OUT warning on its mixer (ADR 0057).
    ("mixer_out_p2", |ui| {
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::B1));
        feed(ui, Input::press(ButtonId::Minus)); // → PART
        feed(ui, Input::turn(EncoderId::C, 1)); // OUT P2
        feed(ui, Input::press(ButtonId::Plus)); // → SENDS
    }),
    // Part 1 on P3: the warning on its sound pages; ALGORITHM falls back to ALG.
    ("algo_out_p3", |ui| {
        init_part(ui, PartId::ALL[0]);
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::B1));
        feed(ui, Input::press(ButtonId::Minus));
        feed(ui, Input::turn(EncoderId::C, 2)); // OUT P3
        feed(ui, Input::press(ButtonId::B1)); // back to the sound pages
    }),
];
