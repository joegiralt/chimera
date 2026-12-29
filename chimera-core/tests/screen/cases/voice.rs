// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub const CASES: &[ScreenCase] = &[
    ("env_a", |ui| {
        to_mod_sub(ui, 1, &reg::ENVELOPE);
        feed(ui, Input::turn(EncoderId::B, 6));
    }),
    ("env_b_env_ad", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::B, 10)); // RISE
    }),
    ("env_b_env_ahr", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::E, 1));
    }),
    ("env_b_env_cycle", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::E, 2));
    }),
    ("env_b_lfo_free", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::A, 1));
    }),
    ("env_b_lfo_sync", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::A, 1));
        feed(ui, Input::turn(EncoderId::E, 1));
    }),
    ("env_b_lfo_lfv", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::A, 1));
        feed(ui, Input::turn(EncoderId::E, 2));
    }),
    ("env_b_burst_ad", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::A, 2));
    }),
    ("env_b_burst_ahr", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::A, 2));
        feed(ui, Input::turn(EncoderId::E, 1));
    }),
    ("env_b_burst_cycle", |ui| {
        to_e3(ui);
        feed(ui, Input::turn(EncoderId::A, 2));
        feed(ui, Input::turn(EncoderId::E, 2));
    }),
    ("spd", |ui| {
        to_mod_sub(ui, 4, &reg::ENV_SPEED);
        feed(ui, Input::turn(EncoderId::B, -1)); // E2 SPEED → FAST
    }),
    ("lfo_classic", |ui| {
        to_mod_sub(ui, 5, &reg::LFO);
        feed(ui, Input::turn(EncoderId::A, 5)); // RATE
    }),
    ("lfo_func", |ui| {
        to_mod_sub(ui, 5, &reg::LFO);
        feed(ui, Input::turn(EncoderId::F, 1)); // TYPE → FUNC
    }),
    ("amp_vel_dimmed", |ui| {
        plus(ui, 3);
        feed(ui, Input::turn(EncoderId::A, 1)); // VEL focused, dimmed
    }),
    // AMP's gate (ADR 0195): LPG, DECAY and STRIKE up, STRIKE focused; VEL
    // live under the strike.
    ("amp_gate", |ui| {
        plus(ui, 3);
        feed(ui, Input::turn(EncoderId::B, 96));
        feed(ui, Input::turn(EncoderId::C, 64));
        feed(ui, Input::turn(EncoderId::D, 127));
    }),
    // AMP › STEREO (ADR 0294): PAN R20, WIDTH 32, WIDTH focused.
    ("amp_stereo", |ui| {
        plus(ui, 3);
        feed(ui, Input::press(ButtonId::Edit));
        feed(ui, Input::turn(EncoderId::A, 20));
        feed(ui, Input::turn(EncoderId::B, -32));
    }),
    // AMP › SENDS: the mixer's SENDS under AMP (after STEREO), REVERB up
    // and focused.
    ("amp_sends", |ui| {
        plus(ui, 3);
        feed(ui, Input::press(ButtonId::Edit));
        feed(ui, Input::press(ButtonId::Edit));
        feed(ui, Input::turn(EncoderId::C, 40));
    }),
    ("amp_vel_live", |ui| {
        plus(ui, 3);
        feed(ui, Input::turn(EncoderId::A, 1));
        prime(ui); // VEL primes the VCA: a permanent column, ALREADY ROUTED
        plus(ui, 1);
        to_matrix(ui); // ENV1 → FREQ
        feed(ui, Input::turn(EncoderId::A, 1)); // ENV2
        feed(ui, Input::turn(EncoderId::B, 2)); // VCA, the third fixed column
        feed(ui, Input::turn(EncoderId::E, 100)); // E2 → VCA
        feed(ui, Input::press(ButtonId::Minus)); // back to AMP: VEL live
    }),
    ("algo_pitch", |ui| {
        to_pitch(ui, EngineType::Algo);
        feed(ui, Input::turn(EncoderId::A, 7)); // PITCH +7
        feed(ui, Input::turn(EncoderId::B, -25)); // FINE -25, focused
    }),
    ("modal_pitch", |ui| {
        load_init(ui, EngineType::Modal);
        to_pitch(ui, EngineType::Modal);
        feed(ui, Input::turn(EncoderId::A, -12)); // PITCH -12, focused
    }),
    ("tape_pitch_musical", |ui| {
        load_init(ui, EngineType::Tape);
        to_pitch(ui, EngineType::Tape);
        feed(ui, Input::turn(EncoderId::E, 1)); // SNAP MUSICAL
        feed(ui, Input::turn(EncoderId::A, 3)); // PITCH +19, focused
    }),
    // PIT's tuner (ADR 0201): middle C sounding at PITCH +7 and FINE -25.
    ("algo_pitch_note", |ui| {
        to_pitch(ui, EngineType::Algo);
        ui.hear_note(
            chimera_core::project::PartId::ALL[0],
            chimera_core::MidiNote::new(60),
            true,
        );
        feed(ui, Input::turn(EncoderId::A, 7));
        feed(ui, Input::turn(EncoderId::B, -25));
    }),
    // A TAPE source with no known root, silent: ROOT ? and the shift, dim.
    ("tape_pitch_root_unknown", |ui| {
        load_init(ui, EngineType::Tape);
        let sound = &mut ui
            .project_mut()
            .edit_part(chimera_core::project::PartId::ALL[0])
            .sound;
        sound.source = Some(chimera_core::storage::TapeSource {
            r: chimera_core::storage::SourceRef {
                crc: 0x5EED,
                frames: 36_000,
                rate: 24_000,
            },
            tune: None,
        });
        sound.params.tape_mut().expect("a TAPE Sound").period = 0.0;
        to_pitch(ui, EngineType::Tape);
        ui.hear_note(
            chimera_core::project::PartId::ALL[0],
            chimera_core::MidiNote::new(60),
            false,
        );
        feed(ui, Input::turn(EncoderId::A, 7));
    }),
    // VA under LARGE: the corner keeps to it.
    ("large_va_pitch_note", |ui| {
        load_init(ui, EngineType::Va);
        to_pitch(ui, EngineType::Va);
        ui.hear_note(
            chimera_core::project::PartId::ALL[0],
            chimera_core::MidiNote::new(57),
            true,
        );
        feed(ui, Input::turn(EncoderId::B, 13));
        large(ui);
    }),
];
