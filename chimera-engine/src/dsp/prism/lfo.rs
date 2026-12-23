// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A tone's LFO: five shapes, a delay, a fade-in and key trigger. Advanced
//! once a block; the tone ramps what it moves per sample. Its phase counts
//! from the delay's end and every shape with a fixed start starts at +1,
//! as the prototype's triangle does (`chimera-utils` `prism::tone`).

use crate::dsp::xorshift_noise;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfoShape {
    Tri,
    Saw,
    Sqr,
    SampleHold,
    Random,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LfoSettings {
    pub shape: LfoShape,
    pub rate_hz: f32,
    pub delay_s: f32,
    pub fade_s: f32,
    /// Restart at each note; off, a note starts at a random point.
    pub key_trigger: bool,
    pub to_pitch_cents: f32,
    pub to_cutoff_oct: f32,
    pub to_amp: f32,
}

impl LfoSettings {
    pub const OFF: LfoSettings = LfoSettings {
        shape: LfoShape::Tri,
        rate_hz: 5.0,
        delay_s: 0.0,
        fade_s: 0.0,
        key_trigger: true,
        to_pitch_cents: 0.0,
        to_cutoff_oct: 0.0,
        to_amp: 0.0,
    };

    pub fn moves_anything(&self) -> bool {
        self.to_pitch_cents != 0.0 || self.to_cutoff_oct != 0.0 || self.to_amp != 0.0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LfoRun {
    turn: f32,
    elapsed_s: f32,
    held: f32,
    next: f32,
    seed: u32,
}

/// −1 … 1 from xorshift32 (Marsaglia 2003).
fn random(seed: &mut u32) -> f32 {
    xorshift_noise(seed)
}

impl LfoRun {
    pub const IDLE: LfoRun = LfoRun {
        turn: 0.0,
        elapsed_s: 0.0,
        held: 0.0,
        next: 0.0,
        seed: 1,
    };

    pub fn start(settings: &LfoSettings, seed: u32) -> LfoRun {
        let mut seed = seed | 1;
        let turn = if settings.key_trigger {
            0.0
        } else {
            0.5 + 0.5 * random(&mut seed)
        };
        let held = random(&mut seed);
        let next = random(&mut seed);
        LfoRun {
            turn,
            elapsed_s: 0.0,
            held,
            next,
            seed,
        }
    }

    /// The value `dt_s` later, −1 … 1, scaled by the fade-in.
    pub fn advance(&mut self, settings: &LfoSettings, dt_s: f32) -> f32 {
        self.elapsed_s += dt_s;
        let past = self.elapsed_s - settings.delay_s;
        if past <= 0.0 {
            return 0.0;
        }
        let fade = if settings.fade_s > 0.0 {
            (past / settings.fade_s).min(1.0)
        } else {
            1.0
        };
        // From the delay's end, not the block's start.
        self.turn += settings.rate_hz.max(0.0) * past.min(dt_s);
        if self.turn >= 1.0 {
            self.turn -= libm::floorf(self.turn);
            self.held = self.next;
            self.next = random(&mut self.seed);
        }
        let turn = self.turn;
        let shape = match settings.shape {
            // from its peak, down first
            LfoShape::Tri => 4.0 * (turn - 0.5).abs() - 1.0,
            LfoShape::Saw => 1.0 - 2.0 * turn,
            LfoShape::Sqr => {
                if turn < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            LfoShape::SampleHold => self.held,
            LfoShape::Random => self.held + (self.next - self.held) * turn,
        };
        shape * fade
    }
}
