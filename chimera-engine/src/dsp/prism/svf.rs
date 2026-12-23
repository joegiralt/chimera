// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A 2-pole state-variable filter, trapezoidal (topology-preserving)
//! integration after V. Zavalishin, "The Art of VA Filter Design" (2012).

use super::convert::BLOCK_F32;
use crate::dsp::algo::math::clampf;
use crate::hw::SAMPLE_RATE_HZ;
use core::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterMode {
    Off,
    Lp,
    Bp,
    Hp,
}

/// Lowest and highest cutoff: under 0.45 fs `tan` stays well behaved.
const LOWEST_HZ: f32 = 10.0;
const HIGHEST_HZ: f32 = SAMPLE_RATE_HZ * 0.45;

/// The integrator gain for `cutoff_hz`: tan as sin over cos, both bank
/// 1's already; libm's `tanf` in bank 2 broke the master tape's split,
/// whose bank-1 stage calls it.
pub fn gain_of(cutoff_hz: f32) -> f32 {
    let angle = PI * clampf(cutoff_hz, LOWEST_HZ, HIGHEST_HZ) / SAMPLE_RATE_HZ;
    libm::sinf(angle) / libm::cosf(angle)
}

/// Damping for `reso` 0 … 1: 2 (no peak) down to 0.04 (never 0, so it
/// cannot run away).
pub fn damping_of(reso: f32) -> f32 {
    2.0 - 2.0 * clampf(reso, 0.0, 1.0) * 0.98
}

/// The resonance a band-pass of quality `quality` needs.
pub fn reso_for_q(quality: f32) -> f32 {
    clampf(1.0 - 0.5 / quality.max(0.5), 0.0, 1.0)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
    gain: f32,
    damping: f32,
}

impl Svf {
    pub const fn new() -> Svf {
        Svf {
            ic1: 0.0,
            ic2: 0.0,
            gain: 0.0,
            damping: 2.0,
        }
    }

    /// The integrator gain now: the cutoff the last sample ran at.
    pub fn gain(&self) -> f32 {
        self.gain
    }

    /// Sets the coefficients at once: for a note's start, before any sound.
    pub fn snap(&mut self, cutoff_hz: f32, reso: f32) {
        self.gain = gain_of(cutoff_hz);
        self.damping = damping_of(reso);
    }

    /// One sample at the current coefficients.
    #[inline(always)]
    pub fn tick(&mut self, input: f32, mode: FilterMode) -> f32 {
        let (gain, damping) = (self.gain, self.damping);
        let a1 = 1.0 / (1.0 + gain * (gain + damping));
        let a2 = gain * a1;
        let a3 = gain * a2;
        let v3 = input - self.ic2;
        let band = a1 * self.ic1 + a2 * v3;
        let low = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * band - self.ic1;
        self.ic2 = 2.0 * low - self.ic2;
        match mode {
            FilterMode::Off => input,
            FilterMode::Lp => low,
            FilterMode::Bp => band,
            FilterMode::Hp => input - damping * band - low,
        }
    }
}

impl Svf {
    /// Filters `buf` in place, gliding the coefficients from where they
    /// are to `cutoff_hz` and `reso` across the block: a sweep never steps.
    pub fn run(
        &mut self,
        buf: &mut [f32; chimera_hal::BLOCK_SIZE],
        mode: FilterMode,
        cutoff_hz: f32,
        reso: f32,
    ) {
        let (gain_to, damping_to) = (gain_of(cutoff_hz), damping_of(reso));
        if mode == FilterMode::Off {
            self.gain = gain_to;
            self.damping = damping_to;
            return;
        }
        let per = 1.0 / BLOCK_F32;
        let gain_step = (gain_to - self.gain) * per;
        let damping_step = (damping_to - self.damping) * per;
        for sample in buf.iter_mut() {
            self.gain += gain_step;
            self.damping += damping_step;
            *sample = self.tick(*sample, mode);
        }
        self.gain = gain_to;
        self.damping = damping_to;
    }
}
