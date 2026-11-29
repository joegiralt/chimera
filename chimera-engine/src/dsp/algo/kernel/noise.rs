// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::blocks::NoiseBlock;
use super::run::sine_at;
use super::{Noise, NoiseState, STEP};
use crate::dsp::algo::env::OpEnv;
use crate::dsp::algo::math::clampf;
use crate::dsp::algo::noise::NOISE_CLAMP;
use crate::dsp::algo::waves::WaveId;
use crate::hw::BLOCK_SIZE;

impl Noise {
    pub(super) fn new(rng: u32, (y1, y2): (f32, f32), b: &NoiseBlock) -> Self {
        let d = |(from, to): (f32, f32)| (to - from) * STEP;
        Noise {
            rng,
            y1,
            y2,
            c: b.c.0,
            dc: d(b.c),
            g: b.c.0 * b.k.0,
            dg: d((b.c.0 * b.k.0, b.c.1 * b.k.1)),
            alpha: b.alpha.0,
            dalpha: d(b.alpha),
            beta: b.beta.0,
            dbeta: d(b.beta),
            sine: WaveId::W1.table(0),
        }
    }

    /// One sample of band noise and tone, ring-modulated by the centre's
    /// sine at phase `p`: scaled before the poles, clamped after them.
    #[inline(always)]
    pub(super) fn tone(&mut self, p: u32) -> f32 {
        let mut r = self.rng;
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        self.rng = r;
        let x = self.g * (r as i32 as f32 * (1.0 / crate::dsp::TWO_POW_31));
        self.y1 += x - self.c * self.y1;
        self.y2 += self.c * (self.y1 - self.y2);
        let y = (self.alpha * clampf(self.y2, -NOISE_CLAMP, NOISE_CLAMP) + self.beta)
            * sine_at(self.sine, p);
        self.g += self.dg;
        self.c += self.dc;
        self.alpha += self.dalpha;
        self.beta += self.dbeta;
        y
    }
}

/// A noise operator's block, as `run_one` renders a table's: `pm`, its
/// links' sum, into the centre's phase (`N` 1; 0 with no links, `pm`
/// unread); no feedback.
#[cfg_attr(feature = "span-count", inline(never))]
pub(super) fn run_noise<const N: usize>(
    st: &mut NoiseState,
    pm: &[f32; BLOCK_SIZE],
    env: &mut OpEnv,
    dst: &mut [f32; BLOCK_SIZE],
    acc: &mut [f32; BLOCK_SIZE],
) {
    let (mut x, mut run) = (*st, env.run());
    for s in 0..BLOCK_SIZE {
        x.phase = x.phase.wrapping_add(x.inc);
        // No links: `pm` is 0.0, so its phase is 0.
        let p = if N == 0 {
            x.phase
        } else {
            x.phase.wrapping_add((pm[s] as i32 as u32) << 8)
        };
        let y = x.n.tone(p) * run.step(env) * x.gain;
        x.gain += x.dgain;
        x.hist = x.prev;
        x.prev = y;
        dst[s] = y;
        acc[s] += x.carrier * y;
        x.carrier += x.dcarrier;
    }
    *st = x;
    env.store(run);
}
