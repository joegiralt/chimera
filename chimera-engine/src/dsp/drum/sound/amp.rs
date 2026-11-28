// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{AmpMode, PadAmp, PadEnv};
use crate::dsp::Unit;
use crate::dsp::lpg;

impl AmpMode {
    pub const ALL: [AmpMode; 2] = [AmpMode::OneShot, AmpMode::Gated];

    pub const fn code(self) -> u8 {
        match self {
            AmpMode::OneShot => 1,
            AmpMode::Gated => 2,
        }
    }

    /// The code's frozen ident (disk_codes_v1's `C` rows).
    pub const fn disk_ident(self) -> &'static str {
        match self {
            AmpMode::OneShot => "ONE_SHOT",
            AmpMode::Gated => "GATED",
        }
    }

    pub const fn from_code(c: u8) -> Option<AmpMode> {
        match c {
            1 => Some(AmpMode::OneShot),
            2 => Some(AmpMode::Gated),
            _ => None,
        }
    }
}

impl PadAmp {
    pub const fn new(env: PadEnv, vel: Unit, gate: lpg::Knobs, mode: AmpMode) -> PadAmp {
        PadAmp {
            env,
            vel,
            gate,
            mode,
        }
    }

    pub const fn env(&self) -> &PadEnv {
        &self.env
    }

    pub fn env_mut(&mut self) -> &mut PadEnv {
        &mut self.env
    }

    pub const fn vel(&self) -> Unit {
        self.vel
    }

    /// The kernel's level at velocity `v` (ADR 0269): 1 − VEL·(1 − v),
    /// as v + (1 − VEL)·(1 − v), exact at both ends: VEL 1 is v (slice
    /// 1's), VEL 0 is 1 at any velocity.
    pub fn level(&self, v: crate::Velocity) -> Unit {
        let v = v.unit();
        Unit::new(v + (1.0 - self.vel.get()) * (1.0 - v))
    }

    pub const fn gate(&self) -> lpg::Knobs {
        self.gate
    }

    pub const fn mode(&self) -> AmpMode {
        self.mode
    }

    pub fn set_vel(&mut self, v: Unit) {
        self.vel = v;
    }

    pub fn set_gate(&mut self, g: lpg::Knobs) {
        self.gate = g;
    }

    pub fn set_mode(&mut self, m: AmpMode) {
        self.mode = m;
    }
}
