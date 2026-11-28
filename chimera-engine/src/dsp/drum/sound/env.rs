// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_midi::value::U7;

use super::{EnvDecay, EnvPos, PadEnv, unit7};
use crate::dsp::Unit;
use crate::dsp::modulator::{EnvSpeed, EnvType, HoldPos};
use crate::params::EnvParams;

impl EnvPos {
    pub const ZERO: EnvPos = EnvPos(U7::ZERO);

    pub const fn new(v: U7) -> EnvPos {
        EnvPos(v)
    }

    pub const fn get(self) -> U7 {
        self.0
    }

    pub fn unit(self) -> Unit {
        unit7(self.0)
    }
}

impl From<U7> for EnvDecay {
    fn from(v: U7) -> EnvDecay {
        if v == U7::MAX {
            EnvDecay::Infinite
        } else {
            EnvDecay::Time(EnvPos(v))
        }
    }
}

impl EnvDecay {
    /// `Time` at 127 is `Infinite`: one value, one code.
    const fn norm(self) -> EnvDecay {
        match self {
            EnvDecay::Time(EnvPos(v)) if v.get() == 127 => EnvDecay::Infinite,
            d => d,
        }
    }

    /// The cell's position: `Infinite` 127.
    pub const fn code(self) -> U7 {
        match self {
            EnvDecay::Time(p) => p.0,
            EnvDecay::Infinite => U7::MAX,
        }
    }
}

impl PadEnv {
    /// At 1 from the hit on, for good: a slice-1 pad's AMP.
    pub const OPEN: PadEnv = PadEnv::new(
        EnvPos::ZERO,
        EnvPos::ZERO,
        EnvDecay::Infinite,
        EnvSpeed::Med,
    );

    pub const fn new(attack: EnvPos, hold: EnvPos, decay: EnvDecay, speed: EnvSpeed) -> PadEnv {
        PadEnv {
            attack,
            hold,
            decay: decay.norm(),
            speed,
        }
    }

    pub const fn attack(&self) -> EnvPos {
        self.attack
    }

    pub const fn hold(&self) -> EnvPos {
        self.hold
    }

    pub const fn decay(&self) -> EnvDecay {
        self.decay
    }

    pub const fn speed(&self) -> EnvSpeed {
        self.speed
    }

    pub fn set_attack(&mut self, p: EnvPos) {
        self.attack = p;
    }

    pub fn set_hold(&mut self, p: EnvPos) {
        self.hold = p;
    }

    pub fn set_decay(&mut self, d: EnvDecay) {
        self.decay = d.norm();
    }

    pub fn set_speed(&mut self, s: EnvSpeed) {
        self.speed = s;
    }

    /// No attack, no hold, no decay: a constant 1.
    pub fn is_open(&self) -> bool {
        *self == PadEnv::OPEN
    }

    /// As Envelope A runs it: AHD one-shot, sustain 0 and release the
    /// decay. An infinite decay is a sustain at 1 (the level holds).
    pub fn env_params(&self) -> EnvParams {
        self.params_at(self.places())
    }

    /// A, H and D as 0..1 places (k / 127); an infinite decay 1.
    pub(super) fn places(&self) -> [f32; 3] {
        let d = self.decay.code();
        [self.attack.0, self.hold.0, d].map(|v| unit7(v).get())
    }

    /// `env_params` with A, H and D at the places `p`; an infinite decay
    /// holds whatever its place.
    pub(super) fn params_at(&self, [attack, hold, d]: [f32; 3]) -> EnvParams {
        let (decay, sustain) = match self.decay {
            EnvDecay::Time(_) => (d, 0.0),
            EnvDecay::Infinite => (1.0, 1.0),
        };
        EnvParams {
            attack,
            hold,
            decay,
            sustain,
            release: decay,
            env_type: EnvType::A,
            speed: self.speed,
            hold_pos: HoldPos::Ahdsr,
            ..EnvParams::default()
        }
    }
}
