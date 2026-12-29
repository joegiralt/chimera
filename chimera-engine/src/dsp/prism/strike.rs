// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A strike: a short attack synthesized as it plays from its recipe, a
//! few exponentially decaying partials and a band-passed noise burst
//! (ADR 0412). Nothing is stored: a recipe is about 30 B of flash.

use super::convert::{PHASE_PER_HZ, trunc_u32};
use super::svf::{FilterMode, Svf, reso_for_q};
use crate::dsp::algo::kernel::sine;
use crate::dsp::algo::math::clampf;
use crate::dsp::xorshift_noise;
use crate::hw::{BLOCK_SIZE, SAMPLE_RATE_HZ};

/// A partial at `ratio` × the note, starting at `level`, falling by 1/e
/// every `decay_s`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Partial {
    pub ratio: f32,
    pub level: f32,
    pub decay_s: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrikeRecipe {
    pub partials: &'static [Partial],
    pub noise_level: f32,
    pub noise_hz: f32,
    pub noise_q: f32,
    pub noise_decay_s: f32,
    /// At most `MAX_LEN_S`; the last `FADE_S` fades out.
    pub len_s: f32,
    /// Lands the strike's peak at 0.9 at C4, as the approved prototype
    /// normalised it (`strike_matches_prototype` prints the value).
    pub gain: f32,
}

pub const MAX_LEN_S: f32 = 0.15;
const FADE_S: f32 = 0.01;
const MAX_PARTIALS: usize = 4;
/// Partials at or above this are left out: they would alias.
const TOP_HZ: f32 = 20_000.0;

pub const GLASS: StrikeRecipe = StrikeRecipe {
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
    noise_hz: 6_000.0,
    noise_q: 0.6,
    noise_decay_s: 0.008,
    len_s: 0.15,
    gain: 0.4373,
};

pub const TINE: StrikeRecipe = StrikeRecipe {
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
    noise_hz: 3_000.0,
    noise_q: 0.4,
    noise_decay_s: 0.004,
    len_s: 0.12,
    gain: 0.6361,
};

/// A flute's breathy chiff: mostly noise, a faint fundamental.
pub const CHIFF: StrikeRecipe = StrikeRecipe {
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
    noise_hz: 2_500.0,
    noise_q: 0.8,
    noise_decay_s: 0.06,
    len_s: 0.12,
    gain: 1.2046,
};

/// A struck wooden bar: the inharmonic partials of a free bar, damped fast.
pub const WOOD: StrikeRecipe = StrikeRecipe {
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
    noise_hz: 1_200.0,
    noise_q: 0.7,
    noise_decay_s: 0.004,
    len_s: 0.15,
    gain: 0.6288,
};

#[derive(Clone, Copy, Debug, Default)]
struct Voice {
    phase: u32,
    step: u32,
    level: f32,
    fall: f32,
}

/// The per-sample multiplier that falls by 1/e every `decay_s`.
fn fall_for(decay_s: f32) -> f32 {
    libm::expf(-1.0 / (decay_s.max(1e-4) * SAMPLE_RATE_HZ))
}

#[derive(Clone, Copy, Debug)]
pub struct Strike {
    partials: [Voice; MAX_PARTIALS],
    count: u8,
    noise: f32,
    noise_fall: f32,
    svf: Svf,
    seed: u32,
    at: u32,
    len: u32,
    fade: u32,
    gain: f32,
}

impl Strike {
    pub fn start(recipe: &'static StrikeRecipe, note_hz: f32, seed: u32) -> Strike {
        let mut partials = [Voice::default(); MAX_PARTIALS];
        let mut count = 0_u8;
        let heard = recipe
            .partials
            .iter()
            .take(MAX_PARTIALS)
            .filter_map(|partial| {
                let hz = partial.ratio * note_hz;
                (hz < TOP_HZ && hz > 0.0).then(|| Voice {
                    phase: 0,
                    step: trunc_u32(hz * PHASE_PER_HZ),
                    level: partial.level,
                    fall: fall_for(partial.decay_s),
                })
            });
        for (slot, voice) in partials.iter_mut().zip(heard) {
            *slot = voice;
            count += 1;
        }
        let mut svf = Svf::new();
        svf.snap(recipe.noise_hz, reso_for_q(recipe.noise_q));
        let len = trunc_u32(clampf(recipe.len_s, FADE_S, MAX_LEN_S) * SAMPLE_RATE_HZ);
        Strike {
            partials,
            count,
            noise: recipe.noise_level,
            noise_fall: fall_for(recipe.noise_decay_s),
            svf,
            seed: seed | 1,
            at: 0,
            len,
            fade: trunc_u32(FADE_S * SAMPLE_RATE_HZ),
            gain: recipe.gain,
        }
    }

    pub fn done(&self) -> bool {
        self.at >= self.len
    }

    /// Adds the next block into `out`.
    pub fn render(&mut self, out: &mut [f32; BLOCK_SIZE]) {
        for sample in out.iter_mut() {
            if self.at >= self.len {
                return;
            }
            let mut sum = 0.0;
            for partial in self.partials.iter_mut().take(usize::from(self.count)) {
                sum += sine(partial.phase) * partial.level;
                partial.phase = partial.phase.wrapping_add(partial.step);
                partial.level *= partial.fall;
            }
            let white = xorshift_noise(&mut self.seed);
            sum += self.svf.tick(white, FilterMode::Bp) * self.noise;
            self.noise *= self.noise_fall;
            let left = self.len - self.at;
            let shape = if left < self.fade {
                // sin²(π/2 · left/fade): the raised-cosine fade
                let ratio = (u64::from(left) << 30_u32).wrapping_div(u64::from(self.fade));
                let turn = sine(u32::try_from(ratio).unwrap_or(0));
                turn * turn
            } else {
                1.0
            };
            *sample += sum * self.gain * shape;
            self.at += 1;
        }
    }
}
