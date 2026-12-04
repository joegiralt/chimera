// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
    // DRUM's pages (ADR 0265): KIT on pad 2, LEVEL touched: the twelve
    // pads, pad 2 framed, the header naming it.
    ("drum_kit", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        feed(ui, Input::turn(EncoderId::C, -10));
    }),
    // PAD touched: its machine's icon large, its hint, MIX + -/+ PAD.
    ("drum_kit_hint", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
    }),
    // MACHINE touched on pad 11: TONE COWBELL beside its icon, large; the
    // cell BELL, its short name, as COWBELL runs into LEVEL.
    ("drum_kit_machine", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 10));
        feed(ui, Input::turn(EncoderId::B, 1));
        feed(ui, Input::turn(EncoderId::B, -1));
    }),
    // MACHINE turned to NONE on pad 1, touched (ADR 0318): the cell
    // NONE, the focus band its shaded box, LEVEL and PAN dimmed, pad 1's
    // icon in the band the box.
    ("drum_kit_none", |ui| {
        load_init(ui, EngineType::Drum);
        let to = chimera_core::dsp::drum::types::PadMachine::None.index();
        feed(ui, Input::turn(EncoderId::B, to as i8));
    }),
    // TONAL on pad 3, touched (ADR 0270): C1 up plays it, tuned at C4.
    ("drum_kit_tonal", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::E, 3));
    }),
    // TONAL on pad 4, CLAP: its band notes CLAP has no PITCH.
    ("drum_kit_tonal_clap", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::E, 4));
    }),
    // KEYS on pad 3, CHOKE A, CHOKE touched.
    ("drum_keys", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 2));
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::B, 1));
        feed(ui, Input::turn(EncoderId::B, -1));
    }),
    // KEYS on pad 3, VARIETY turned to 64 (ADR 0372): the pad step's
    // gesture and what VARIETY does to a hit.
    ("drum_keys_variety", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 2));
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::D, 64));
    }),
    // KIT on pad 1, KIT VARIETY turned to 150 %.
    ("drum_kit_variety", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::F, 50));
    }),
    // KEYS on pad 3, CHOKE turned A to OFF: a 9th voice group, held
    // dimmed with its reason (ADR 0280).
    ("drum_keys_ninth", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 2));
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::B, -1));
    }),
    // MCH on pad 1, TONE KICK: its six knobs in its own words.
    ("drum_mch_kick", |ui| {
        load_init(ui, EngineType::Drum);
        plus(ui, 1);
    }),
    // MCH on PLAIN NOISE: DECAY and TONE, the rest empty.
    ("drum_mch_noise", |ui| {
        load_init(ui, EngineType::Drum);
        let to = chimera_core::dsp::drum::types::Machine::PlainNoise.index();
        feed(ui, Input::turn(EncoderId::B, to as i8));
        plus(ui, 1);
    }),
    // MORE on TONE KICK: MACHINE, START, HARMONICS.
    ("drum_more", |ui| {
        load_init(ui, EngineType::Drum);
        plus(ui, 1);
        tap(ui, ButtonId::Edit);
    }),
    // DRUM's FLT on pad 2, LADDER (ADR 0269): the pad's curve, Q up and
    // FREQ down, FREQ touched; FX TYPE and FX PLACE the Part's.
    ("drum_flt_ladder", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 2);
        feed(ui, Input::turn(EncoderId::A, 3));
        feed(ui, Input::turn(EncoderId::C, 60));
        feed(ui, Input::turn(EncoderId::F, -80));
    }),
    // A SEM pad, FREQ down: MODE (the LP-notch-HP pot) mid-way and
    // touched, the curve a notch.
    ("drum_flt_sem", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 2);
        feed(ui, Input::turn(EncoderId::A, 4));
        feed(ui, Input::turn(EncoderId::F, -80));
        feed(ui, Input::turn(EncoderId::D, 64));
    }),
    // KIND touched: the band's hint, MIX + -/+ PAD.
    ("drum_flt_hint", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 2);
        feed(ui, Input::turn(EncoderId::A, 1));
        feed(ui, Input::turn(EncoderId::A, -1));
    }),
    // FX TYPE touched, the Part's on the pad's page: MIX + -/+ steps the
    // pad there too, said in its band.
    ("drum_flt_fx_hint", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 2);
        feed(ui, Input::turn(EncoderId::B, 1));
        feed(ui, Input::turn(EncoderId::B, -1));
    }),
    // FLT › MOD on a SEM pad: OUTPUT the pad's, touched, the header the pad.
    ("drum_fmd_sem", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 2);
        feed(ui, Input::turn(EncoderId::A, 4));
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::F, 1));
    }),
    // AMP on pad 2: its AHD, DECAY touched down from INF.
    ("drum_amp", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 3);
        feed(ui, Input::turn(EncoderId::C, -40));
    }),
    // AMP › GATE: LPG up, touched.
    ("drum_gate", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 3);
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::B, 40));
    }),
    // MOD › PENV: the pad's mod envelope, ATTACK touched.
    ("drum_penv", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 4);
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::A, 20));
    }),
    // MOD › PLFO: WAVE SQUARE, touched, in full.
    ("drum_plfo", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 4);
        tap(ui, ButtonId::Edit);
        tap(ui, ButtonId::Edit);
        feed(ui, Input::turn(EncoderId::A, 3));
    }),
    // MOD › ROUTE: route 2, SOURCE touched.
    ("drum_route", |ui| {
        load_init(ui, EngineType::Drum);
        feed(ui, Input::turn(EncoderId::A, 1));
        plus(ui, 4);
        for _ in 0..3 {
            tap(ui, ButtonId::Edit);
        }
        feed(ui, Input::turn(EncoderId::A, 1));
        feed(ui, Input::turn(EncoderId::B, 2));
    }),
];
