// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM Sounds the suites share: the prototype's bell pad and four SAWs.

use chimera_core::addr::Tone;
use chimera_core::dsp::prism::params::{ToneParams, Wave};
use chimera_core::dsp::prism::svf::FilterMode;
use chimera_core::params::{EngineType, ParamSnapshot};

/// WAVE codes (`PRISM_WAVES`).
pub const SAW: u8 = 9;
pub const SSAW: u8 = 15;
pub const RING: u8 = 16;
pub const GLASS: u8 = 21;

/// Blocks a second at 48 kHz.
pub const BLOCKS_PER_S: usize = 750;

pub fn wave(code: u8) -> Wave {
    Wave::from_code(code).expect("a WAVE code")
}

pub fn prism() -> ParamSnapshot {
    ParamSnapshot::for_engine(EngineType::Prism)
}

pub fn tone_mut(sound: &mut ParamSnapshot, tone: Tone) -> &mut ToneParams {
    sound.prism_mut().expect("a PRISM Sound").tone_mut(tone)
}

/// The prototype's glassy bell pad (`chimera-utils` `prism::sounds::
/// bell_pad`) on the storage laws: a GLASS strike over a RING an octave
/// up that dies over 1.2 s, and two detuned pads (SAW, SSAW) swelling
/// under a low-pass that opens over 3 s.
pub fn bell_pad() -> ParamSnapshot {
    let mut sound = prism();
    *tone_mut(&mut sound, Tone::A) = ToneParams {
        on: true,
        wave: wave(GLASS),
        level: 60,
        ..ToneParams::DEFAULT
    };
    let ring = tone_mut(&mut sound, Tone::B);
    *ring = ToneParams {
        on: true,
        wave: wave(RING),
        level: 40,
        coarse: 12,
        ..ToneParams::DEFAULT
    };
    (ring.amp.attack, ring.amp.decay, ring.amp.sustain) = (19, 82, 0);
    for (tone, code, fine, pan) in [(Tone::C, SAW, 7, -32), (Tone::D, SSAW, -7, 32)] {
        let pad = tone_mut(&mut sound, tone);
        *pad = ToneParams {
            on: true,
            wave: wave(code),
            level: 34,
            fine,
            pan,
            filter: FilterMode::Lp,
            cutoff: 800.0,
            filter_env: 20,
            ..ToneParams::DEFAULT
        };
        (pad.amp.attack, pad.amp.release) = (84, 82);
        let env = &mut sound
            .prism_mut()
            .expect("a PRISM Sound")
            .mods_mut(tone)
            .filter_env;
        (env.attack, env.decay, env.sustain, env.release) = (92, 0, 127, 80);
    }
    sound
}

/// Four SAW tones over the keyboard.
pub fn four_saws() -> ParamSnapshot {
    let mut sound = prism();
    for tone in Tone::ALL {
        *tone_mut(&mut sound, tone) = ToneParams {
            on: true,
            ..ToneParams::DEFAULT
        };
    }
    sound
}
