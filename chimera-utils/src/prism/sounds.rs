// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The three sounds the design is judged by (glassy bell pad, brass stab,
//! breathy choir) and a short phrase for each.

use super::patch::{Patch, Phrase};
use super::recipe::{
    GLASS, VOWEL_AH, VOWEL_OO, render_attack, render_breath, render_harmonics, render_vowel,
};
use super::tone::{Env, FilterMode, Lfo, ONE_SHOT_ROOT, ToneParams, Wave};
use std::sync::Arc;

const SAW: usize = 9;
const SSAW: usize = 15;

pub(super) fn note_hz(note: u8) -> f32 {
    440.0 * 2f32.powf((f32::from(note) - 69.0) / 12.0)
}

/// An envelope from 0: attack, decay to `sustain`, release.
pub(super) fn adsr(attack_s: f32, decay_s: f32, sustain: f32, release_s: f32) -> Env {
    Env {
        times_s: [attack_s, decay_s, 0.0, release_s],
        levels: [1.0, sustain, sustain, 0.0],
    }
}

pub(super) fn still() -> Env {
    Env {
        times_s: [0.0; 4],
        levels: [0.0; 4],
    }
}

pub(super) fn tone(wave: Wave, level: f32) -> ToneParams {
    ToneParams {
        wave,
        coarse_st: 0.0,
        fine_cents: 0.0,
        level,
        pan: 0.0,
        pitch_env: still(),
        pitch_env_cents: 0.0,
        filter: FilterMode::Off,
        cutoff_hz: 20_000.0,
        reso: 0.0,
        filter_env: still(),
        filter_env_oct: 0.0,
        vel_to_cutoff_oct: 0.0,
        amp_env: adsr(0.0, 0.0, 1.0, 0.3),
        vel_to_amp: 0.5,
        lfos: [Lfo::OFF, Lfo::OFF],
    }
}

/// A period rendered for each note's own pitch.
pub(super) fn per_note(render: impl Fn(f32) -> Vec<f32> + Send + Sync + 'static) -> Wave {
    Wave::PerNote(Arc::new(render))
}

pub fn bell_pad() -> Patch {
    let strike = tone(
        Wave::OneShot(render_attack(&GLASS, note_hz(ONE_SHOT_ROOT))),
        0.22,
    );
    let mut ring = tone(
        per_note(|hz| render_harmonics(&[(1, 1.0), (3, 0.5), (4, 0.35), (7, 0.2)], hz)),
        0.10,
    );
    ring.coarse_st = 12.0;
    ring.amp_env = Env {
        times_s: [0.005, 1.2, 0.0, 0.3],
        levels: [1.0, 0.0, 0.0, 0.0],
    };
    let pad = |table: usize, cents: f32, pan: f32| {
        let mut layer = tone(Wave::Table(table), 0.07);
        layer.fine_cents = cents;
        layer.pan = pan;
        layer.amp_env = adsr(1.5, 0.0, 1.0, 1.2);
        layer.filter = FilterMode::Lp;
        layer.cutoff_hz = 800.0;
        layer.filter_env = Env {
            times_s: [3.0, 0.0, 0.0, 1.0],
            levels: [1.0, 1.0, 1.0, 0.0],
        };
        layer.filter_env_oct = 1.0;
        layer
    };
    Patch {
        name: "bell-pad",
        tones: vec![strike, ring, pad(SAW, 7.0, -0.5), pad(SSAW, -7.0, 0.5)],
        chorus: 0.6,
        reverb: 0.35,
    }
}

pub fn brass() -> Patch {
    let layer = |cents: f32, pan: f32| {
        let mut saw = tone(Wave::Table(SAW), 0.11);
        saw.fine_cents = cents;
        saw.pan = pan;
        saw.amp_env = adsr(0.01, 0.2, 0.8, 0.15);
        saw.filter = FilterMode::Lp;
        saw.cutoff_hz = 400.0;
        saw.reso = 0.15;
        saw.filter_env = Env {
            times_s: [0.04, 0.3, 0.0, 0.15],
            levels: [3.5 / 3.5, 1.5 / 3.5, 1.5 / 3.5, 0.0],
        };
        saw.filter_env_oct = 3.5;
        saw.vel_to_cutoff_oct = 1.5;
        saw.pitch_env = Env {
            times_s: [0.06, 0.0, 0.0, 0.0],
            levels: [0.0, 0.0, 0.0, -1.0],
        };
        saw.pitch_env_cents = 30.0;
        saw
    };
    Patch {
        name: "brass",
        tones: vec![layer(6.0, -0.3), layer(-6.0, 0.3)],
        chorus: 0.3,
        reverb: 0.2,
    }
}

pub fn choir() -> Patch {
    let vowel = |formants: &'static [super::recipe::Formant], cents: f32, pan: f32| {
        let mut voice = tone(per_note(|hz| render_vowel(formants, hz)), 0.09);
        voice.fine_cents = cents;
        voice.pan = pan;
        voice.amp_env = adsr(0.6, 0.0, 1.0, 1.0);
        voice.lfos[0] = Lfo {
            rate_hz: 5.0,
            delay_s: 0.4,
            fade_s: 0.8,
            to_pitch_cents: 18.0,
            ..Lfo::OFF
        };
        voice
    };
    let mut breath = tone(Wave::OneShot(render_breath(3)), 0.05);
    breath.filter = FilterMode::Bp;
    breath.cutoff_hz = 1_800.0;
    breath.reso = 0.2;
    breath.amp_env = adsr(0.3, 0.0, 1.0, 0.8);
    Patch {
        name: "choir",
        tones: vec![
            vowel(&VOWEL_AH, 0.0, -0.4),
            vowel(&VOWEL_OO, -5.0, 0.4),
            breath,
        ],
        chorus: 0.5,
        reverb: 0.45,
    }
}

pub(super) fn chord(at_s: f64, notes: &[u8], vel: f32, len_s: f64) -> Vec<(f64, u8, f32, f64)> {
    notes.iter().map(|&note| (at_s, note, vel, len_s)).collect()
}

pub fn phrases() -> Vec<(Patch, Phrase)> {
    let bell_notes = [
        chord(0.0, &[48, 55, 62, 64, 71], 0.8, 3.0),
        chord(3.0, &[45, 52, 59, 60, 67], 0.8, 3.0),
    ]
    .concat();
    let beat = 60.0 / 110.0;
    let stab_vels = [0.9, 0.6, 0.7, 1.0, 0.6, 0.8, 0.7, 1.0];
    let stab_notes = stab_vels
        .iter()
        .enumerate()
        .flat_map(|(step, &vel)| {
            chord(
                step as f64 * beat * 0.75,
                &[48, 51, 53, 55],
                vel,
                beat * 0.3,
            )
        })
        .collect();
    let choir_notes = [
        chord(0.0, &[50, 57, 60, 64], 0.7, 2.5),
        chord(2.5, &[43, 53, 57, 64], 0.7, 2.5),
        chord(5.0, &[48, 55, 59, 64], 0.7, 2.5),
    ]
    .concat();
    vec![
        (
            bell_pad(),
            Phrase {
                name: "bell-pad",
                notes: bell_notes,
                len_s: 6.0,
            },
        ),
        (
            brass(),
            Phrase {
                name: "brass",
                notes: stab_notes,
                len_s: 8.0 * beat * 0.75,
            },
        ),
        (
            choir(),
            Phrase {
                name: "choir",
                notes: choir_notes,
                len_s: 7.5,
            },
        ),
    ]
}
