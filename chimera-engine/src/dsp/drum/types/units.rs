// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::clampf;

/// A time in seconds, 0..=60; NaN is 0. A decay's T60, a sweep's tau.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Seconds(f32);

impl Seconds {
    pub const fn new(v: f32) -> Seconds {
        Seconds(clampf(v, 0.0, 60.0))
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

/// A frequency or time ratio, 0..=16; NaN is 0.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Ratio(f32);

impl Ratio {
    pub const fn new(v: f32) -> Ratio {
        Ratio(clampf(v, 0.0, 16.0))
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

/// A linear level factor, 0..=16; NaN is 0.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Gain(f32);

impl Gain {
    pub const fn new(v: f32) -> Gain {
        Gain(clampf(v, 0.0, 16.0))
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

/// A pitch offset in fractional semitones, −48..=48; NaN is −48.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Semis(f32);

impl Semis {
    pub const fn new(v: f32) -> Semis {
        Semis(clampf(v, -48.0, 48.0))
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

/// A rate of events a second (grains, jingles), 0..=48 000; NaN is 0.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct PerSecond(f32);

impl PerSecond {
    pub const fn new(v: f32) -> PerSecond {
        PerSecond(clampf(v, 0.0, SampleRate::HW.hz()))
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

/// The rate a kernel runs at, in Hz; never 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleRate(u32);

impl SampleRate {
    /// The DACs' rate.
    pub const HW: SampleRate = SampleRate(crate::hw::SAMPLE_RATE);

    pub const fn new(hz: u32) -> Option<SampleRate> {
        if hz > 0 { Some(SampleRate(hz)) } else { None }
    }

    pub const fn get(self) -> u32 {
        self.0
    }

    pub const fn hz(self) -> f32 {
        self.0 as f32
    }
}

/// A hit's noise and jitter seed: a new one each hit, as the prototypes
/// take theirs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitSeed(u32);

impl HitSeed {
    pub const fn new(s: u32) -> HitSeed {
        HitSeed(s)
    }

    pub const fn get(self) -> u32 {
        self.0
    }

    /// The next hit's seed: one step of the prototypes' LCG.
    pub const fn next(self) -> HitSeed {
        HitSeed(self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223))
    }
}
