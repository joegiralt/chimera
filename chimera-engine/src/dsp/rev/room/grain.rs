// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::f32::consts::LOG2_E;

use crate::dsp::algo::math::{exp2, log2};
use crate::dsp::ring::FULL_SCALE;

use super::super::WET_ROOM;
use super::super::parts::pow2;
use super::tables::{K_MIN, PER_MS};
use super::{Grain, GrainDecay, GrainGate, Knee, Lsb13, Ms, RingLsb, Seconds, Tilt};

impl Lsb13 {
    /// `x` LSBs: a grain, so above 0 and under 64 (−42 dBFS).
    pub const fn new(x: f32) -> Self {
        assert!(x > 0.0 && x < 64.0, "a grain: 0 < LSB13 < 64");
        Self(x)
    }

    pub const fn get(self) -> f32 {
        self.0
    }

    /// The same level on one side of ROOM's return, before the wet gain.
    pub const fn ring(self) -> RingLsb {
        RingLsb(self.0 / 4096.0 * FULL_SCALE / WET_ROOM)
    }
}

impl RingLsb {
    pub const fn new(x: f32) -> Self {
        assert!(x >= 0.0, "a level: not negative");
        Self(x)
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

impl Ms {
    pub const fn new(x: f32) -> Self {
        assert!(x > 0.0, "a time constant: positive");
        Self(x)
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

impl Knee {
    pub const fn new(x: f32) -> Self {
        assert!(x > 0.0, "a knee: positive");
        Self(x)
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

impl Tilt {
    pub const fn new(x: f32) -> Self {
        assert!(x >= 0.0 && x < 1.0, "a tilt: 0 ≤ x < 1");
        Self(x)
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

impl Seconds {
    pub const fn new(x: f32) -> Self {
        assert!(x > 0.0, "a time: positive");
        Self(x)
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

impl GrainDecay {
    /// A slope from 0 (no law) to 1 (the level in proportion), over DECAY's
    /// range from `shortest` up.
    pub const fn new(full: Seconds, slope: f32, shortest: Seconds) -> Self {
        assert!(slope >= 0.0 && slope <= 1.0, "a slope: 0 to 1");
        let r = shortest.0 / full.0;
        let least = exp2(slope * log2(if r < 1.0 { r } else { 1.0 }));
        Self { full, slope, least }
    }

    /// The level's share at `rt60_s`, 0–1.
    #[inline(always)]
    pub fn share(&self, rt60_s: f32) -> f32 {
        pow2(self.slope * log2((rt60_s * (1.0 / self.full.0)).min(1.0)))
    }
}

impl GrainGate {
    /// A floor of half a ring LSB or more: a dead tail's envelope falls
    /// under it in finite time, so the gate shuts exactly.
    pub const fn new(env: Ms, small: Knee, large: Knee, floor: RingLsb) -> Self {
        assert!(floor.get() >= 0.5, "the floor: half a ring LSB or more");
        Self {
            env,
            small,
            large,
            floor,
            rise: log2(large.0 / small.0),
        }
    }

    /// The knee at SIZE's `k`.
    #[inline(always)]
    pub fn knee(&self, k: f32) -> f32 {
        let x = (k - K_MIN) * (1.0 / (1.0 - K_MIN));
        self.small.0 * pow2(x * self.rise)
    }

    pub const fn env(&self) -> Ms {
        self.env
    }

    pub const fn floor(&self) -> RingLsb {
        self.floor
    }
}

impl Grain {
    /// The gate's floor under its knee at both ends of SIZE (the knee's
    /// geometric, so between them too): the gate opens on a tail.
    pub const fn new(
        level: Lsb13,
        decay: GrainDecay,
        gate: GrainGate,
        tilt: Tilt,
        seed: u32,
    ) -> Self {
        // The knee's threshold is knee × level × DECAY's share: the floor
        // under it at the least share, both ends of SIZE.
        let ring = level.ring().get() * decay.least;
        assert!(
            gate.floor.0 < gate.small.0 * ring && gate.floor.0 < gate.large.0 * ring,
            "the gate's floor under its knee at the shortest DECAY"
        );
        Self {
            level,
            decay,
            gate,
            tilt,
            seed,
        }
    }

    pub const fn level(&self) -> Lsb13 {
        self.level
    }

    pub const fn decay(&self) -> GrainDecay {
        self.decay
    }

    pub const fn gate(&self) -> GrainGate {
        self.gate
    }

    pub const fn tilt(&self) -> Tilt {
        self.tilt
    }

    /// The noise source's seed: every fresh ROOM draws the same grain.
    pub const fn seed(&self) -> u32 {
        self.seed
    }
}

/// DECAY's shortest RT60, s.
const SHORTEST_RT60: f32 = match crate::dsp::reverb::ROOM.time {
    crate::dsp::reverb::TimeLaw::Decay { rt60_s } => rt60_s.lo,
    _ => panic!("ROOM's TIME is a DECAY"),
};
/// ROOM's GRAIN, fitted by the GRAIN metric (ADR 0095).
pub const GRAIN: Grain = Grain::new(
    Lsb13::new(2.6),
    GrainDecay::new(Seconds::new(0.8), 0.5, Seconds::new(SHORTEST_RT60)),
    GrainGate::new(
        Ms::new(20.0),
        Knee::new(0.8),
        Knee::new(135.0),
        RingLsb::new(1.0),
    ),
    Tilt::new(0.3),
    0x2545_f491,
);
/// The envelope's one-pole coefficient at the ring's rate.
pub(super) const GRAIN_ENV_A: f32 = 1.0 - exp2(-LOG2_E / (GRAIN.gate.env.0 * PER_MS));
/// The LCG's top 16 bits (±32768, RMS 32768/√3), tilted, to the level per
/// side.
pub(super) const GRAIN_K: f32 = GRAIN.level.ring().0 * 1.732_050_8
    / 32_768.0
    / exp2(0.5 * log2(1.0 + GRAIN.tilt.0 * GRAIN.tilt.0));

/// One step of GRAIN's LCG (Numerical Recipes').
#[inline(always)]
pub(super) const fn lcg(x: u32) -> u32 {
    x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223)
}

/// One step back: 4 276 115 653 is 1 664 525's inverse mod 2³².
#[inline(always)]
pub(super) const fn lcg_back(x: u32) -> u32 {
    x.wrapping_sub(1_013_904_223).wrapping_mul(4_276_115_653)
}

/// A state's draw: its top 16 bits, signed.
#[inline(always)]
pub(super) fn draw(x: u32) -> f32 {
    (x as i32 >> 16) as f32
}
