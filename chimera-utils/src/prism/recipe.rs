// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Waves made from recipes, never stored: struck attacks (decaying
//! partials plus band-passed noise), vowels (harmonics weighted by
//! formants), plain harmonic cycles and breath noise.

use super::tone::{FilterMode, RATE, Svf, TOP_HZ};
use crate::stim::Rng;
use chimera_waves::WAVE_LEN;
use core::f32::consts::{PI, TAU};
use std::sync::Arc;

pub struct Partial {
    pub ratio: f32,
    pub level: f32,
    pub decay_s: f32,
}

pub struct AttackRecipe {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "read by the firmware comparison only")
    )]
    pub name: &'static str,
    pub partials: &'static [Partial],
    pub noise_level: f32,
    pub noise_bp_hz: f32,
    pub noise_q: f32,
    pub noise_decay_s: f32,
    pub len_s: f32,
}

pub struct Formant {
    pub hz: f32,
    pub width_hz: f32,
    pub gain: f32,
}

/// The longest attack: 150 ms.
const MAX_ATTACK_S: f32 = 0.15;
/// The raised-cosine fade that ends every attack.
const FADE_S: f32 = 0.01;
const PEAK: f32 = 0.9;

/// A free bar's mode ratios, retuned by ear.
pub const GLASS: AttackRecipe = AttackRecipe {
    name: "GLASS",
    partials: &[
        Partial {
            ratio: 1.0,
            level: 1.0,
            decay_s: 0.5,
        },
        Partial {
            ratio: 2.76,
            level: 0.6,
            decay_s: 0.25,
        },
        Partial {
            ratio: 5.40,
            level: 0.35,
            decay_s: 0.12,
        },
        Partial {
            ratio: 8.93,
            level: 0.2,
            decay_s: 0.06,
        },
    ],
    noise_level: 0.15,
    noise_bp_hz: 6_000.0,
    noise_q: 0.6,
    noise_decay_s: 0.008,
    len_s: 0.15,
};

pub const TINE: AttackRecipe = AttackRecipe {
    name: "TINE",
    partials: &[
        Partial {
            ratio: 1.0,
            level: 1.0,
            decay_s: 0.6,
        },
        Partial {
            ratio: 7.0,
            level: 0.4,
            decay_s: 0.05,
        },
        Partial {
            ratio: 15.6,
            level: 0.15,
            decay_s: 0.02,
        },
    ],
    noise_level: 0.08,
    noise_bp_hz: 3_000.0,
    noise_q: 0.4,
    noise_decay_s: 0.004,
    len_s: 0.12,
};

/// Textbook averages for an adult voice, retuned by ear.
pub const VOWEL_AH: [Formant; 3] = [
    Formant {
        hz: 730.0,
        width_hz: 80.0,
        gain: 1.0,
    },
    Formant {
        hz: 1_090.0,
        width_hz: 90.0,
        gain: 0.5,
    },
    Formant {
        hz: 2_440.0,
        width_hz: 120.0,
        gain: 0.25,
    },
];

pub const VOWEL_OO: [Formant; 3] = [
    Formant {
        hz: 300.0,
        width_hz: 60.0,
        gain: 1.0,
    },
    Formant {
        hz: 870.0,
        width_hz: 80.0,
        gain: 0.4,
    },
    Formant {
        hz: 2_240.0,
        width_hz: 120.0,
        gain: 0.15,
    },
];

fn scale_to_peak(samples: &mut [f32]) {
    let peak = samples
        .iter()
        .fold(0.0f32, |most, sample| most.max(sample.abs()));
    if peak > 0.0 {
        samples.iter_mut().for_each(|sample| *sample *= PEAK / peak);
    }
}

/// A struck attack for `root_hz`, at most 150 ms, ending in a 10 ms fade.
pub fn render_attack(recipe: &AttackRecipe, root_hz: f32) -> Arc<[f32]> {
    let len = (recipe.len_s.min(MAX_ATTACK_S) * RATE) as usize;
    let fade = (FADE_S * RATE) as usize;
    let mut rng = Rng::new(7);
    let mut svf = Svf::default();
    let reso = (1.0 - 0.5 / recipe.noise_q.max(0.5)).clamp(0.0, 1.0);
    let mut out: Vec<f32> = (0..len)
        .map(|idx| {
            let at_s = idx as f32 / RATE;
            let tonal: f32 = recipe
                .partials
                .iter()
                .filter(|partial| root_hz * partial.ratio < TOP_HZ)
                .map(|partial| {
                    partial.level
                        * (TAU * root_hz * partial.ratio * at_s).sin()
                        * (-at_s / partial.decay_s).exp()
                })
                .sum();
            let white = rng.uniform() as f32 * 2.0 - 1.0;
            let noise = svf.process(white, recipe.noise_bp_hz, reso, FilterMode::Bp)
                * recipe.noise_level
                * (-at_s / recipe.noise_decay_s).exp();
            tonal + noise
        })
        .collect();
    scale_to_peak(&mut out);
    for (step, sample) in out[len - fade..].iter_mut().enumerate() {
        let left = (fade - step) as f32 / fade as f32;
        *sample *= 0.5 - 0.5 * (PI * left).cos();
    }
    out.into()
}

/// One period of `WAVE_LEN` samples from (harmonic, level) pairs, every
/// harmonic of `note_hz` at or above `TOP_HZ` left out.
pub fn render_harmonics(levels: &[(usize, f32)], note_hz: f32) -> Vec<f32> {
    let mut cycle: Vec<f32> = (0..WAVE_LEN)
        .map(|idx| {
            let turn = idx as f32 / WAVE_LEN as f32;
            levels
                .iter()
                .filter(|(harmonic, _)| {
                    (*harmonic as f32) * note_hz < TOP_HZ && *harmonic < WAVE_LEN / 2
                })
                .map(|(harmonic, level)| level * (TAU * *harmonic as f32 * turn).sin())
                .sum()
        })
        .collect();
    scale_to_peak(&mut cycle);
    cycle
}

/// A vowel's period: harmonic k weighted by the formants' Gaussians at
/// k × `note_hz`.
pub fn render_vowel(formants: &[Formant], note_hz: f32) -> Vec<f32> {
    let levels: Vec<(usize, f32)> = (1..WAVE_LEN / 2)
        .map(|harmonic| {
            let at_hz = harmonic as f32 * note_hz;
            let level = formants
                .iter()
                .map(|formant| {
                    formant.gain * (-((at_hz - formant.hz) / formant.width_hz).powi(2)).exp()
                })
                .sum();
            (harmonic, level)
        })
        .collect();
    render_harmonics(&levels, note_hz)
}

/// Six seconds of white noise (a one-shot resampled per note: long enough
/// for a held chord at any key); the tone's band-pass shapes it into breath.
pub fn render_breath(seed: u32) -> Arc<[f32]> {
    let mut rng = Rng::new(seed);
    let mut noise: Vec<f32> = (0..6 * RATE as usize)
        .map(|_| rng.uniform() as f32 * 2.0 - 1.0)
        .collect();
    scale_to_peak(&mut noise);
    noise.into()
}

/// A flute's breathy chiff: mostly noise, a faint fundamental.
pub const CHIFF: AttackRecipe = AttackRecipe {
    name: "CHIFF",
    partials: &[
        Partial {
            ratio: 1.0,
            level: 0.3,
            decay_s: 0.08,
        },
        Partial {
            ratio: 2.0,
            level: 0.15,
            decay_s: 0.04,
        },
    ],
    noise_level: 1.0,
    noise_bp_hz: 2_500.0,
    noise_q: 0.8,
    noise_decay_s: 0.06,
    len_s: 0.12,
};

/// A struck wooden bar: the inharmonic partials of a free bar, damped fast.
pub const WOOD: AttackRecipe = AttackRecipe {
    name: "WOOD",
    partials: &[
        Partial {
            ratio: 1.0,
            level: 1.0,
            decay_s: 0.12,
        },
        Partial {
            ratio: 3.93,
            level: 0.5,
            decay_s: 0.04,
        },
        Partial {
            ratio: 9.0,
            level: 0.25,
            decay_s: 0.015,
        },
    ],
    noise_level: 0.2,
    noise_bp_hz: 1_200.0,
    noise_q: 0.7,
    noise_decay_s: 0.004,
    len_s: 0.15,
};
