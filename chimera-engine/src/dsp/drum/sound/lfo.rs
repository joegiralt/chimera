// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_midi::value::U7;

use super::{LfoMode, PadLfo, u7, unit7};
use crate::block::DiskCode;
use crate::dsp::lfo::{LFO_SPECS, LfoParams, LfoShape};

impl LfoMode {
    pub const ALL: [LfoMode; 2] = [LfoMode::Free, LfoMode::Trig];

    pub const fn code(self) -> u8 {
        match self {
            LfoMode::Free => 1,
            LfoMode::Trig => 2,
        }
    }

    /// The code's frozen ident (disk_codes_v1's `C` rows).
    pub const fn disk_ident(self) -> &'static str {
        match self {
            LfoMode::Free => "FREE",
            LfoMode::Trig => "TRIG",
        }
    }

    pub const fn from_code(c: u8) -> Option<LfoMode> {
        match c {
            1 => Some(LfoMode::Free),
            2 => Some(LfoMode::Trig),
            _ => None,
        }
    }
}

impl PadLfo {
    /// SINE, free, full depth, SPEED 6 (~0.95 Hz on RATE's line).
    pub const DEFAULT: PadLfo =
        PadLfo::new(LfoShape::Sine, u7(6), U7::MAX, U7::ZERO, LfoMode::Free);

    pub const fn new(wave: LfoShape, speed: U7, depth: U7, phase: U7, mode: LfoMode) -> PadLfo {
        PadLfo {
            wave,
            speed,
            depth,
            phase,
            mode,
        }
    }

    pub const fn wave(&self) -> LfoShape {
        self.wave
    }

    pub const fn speed(&self) -> U7 {
        self.speed
    }

    pub const fn depth(&self) -> U7 {
        self.depth
    }

    pub const fn phase(&self) -> U7 {
        self.phase
    }

    pub const fn mode(&self) -> LfoMode {
        self.mode
    }

    pub fn set_wave(&mut self, w: LfoShape) {
        self.wave = w;
    }

    pub fn set_speed(&mut self, s: U7) {
        self.speed = s;
    }

    pub fn set_depth(&mut self, d: U7) {
        self.depth = d;
    }

    pub fn set_phase(&mut self, p: U7) {
        self.phase = p;
    }

    pub fn set_mode(&mut self, m: LfoMode) {
        self.mode = m;
    }

    /// As `Lfo` runs it: SPEED on LFO RATE's range.
    pub fn lfo_params(&self) -> LfoParams {
        self.params_at([self.speed, self.depth, self.phase].map(|v| unit7(v).get()))
    }

    /// `lfo_params` with SPEED, DEPTH and PHASE at the 0..1 places `p`.
    pub(super) fn params_at(&self, [speed, depth, phase]: [f32; 3]) -> LfoParams {
        LfoParams {
            rate: LFO_SPECS[LfoParams::RATE.0 as usize].denormalize(speed),
            shape: self.wave.disk_code(),
            sync: match self.mode {
                LfoMode::Free => 0,
                LfoMode::Trig => 1,
            },
            phase_offset: phase,
            depth,
            ..LfoParams::default()
        }
    }
}
