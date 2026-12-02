// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! MODAL's settings a held note follows (ADR 0360): BODY, COUPLE and HALO,
//! glided here in their own 0..1, whatever gain each sets.

/// The knobs' 30 ms a block of 64 at 48 kHz, `1 − exp(−64 / 1440)`.
pub(super) const LIVE_GLIDE: f32 = 0.043_47;
/// A sample's share of a block's ramp.
pub(super) const BLOCK_SHARE: f32 = 1.0 / 64.0;
const _: () = assert!(
    chimera_hal::BLOCK_SIZE == 64,
    "BLOCK_SHARE and LIVE_GLIDE are a block of 64's"
);
/// So near its setting, a glide lands on it: under half a 7-bit CC step.
const LIVE_LAND: f32 = 1e-3;

/// A live setting as the note plays it: its bits over `NO_SETTING`'s, so
/// a fresh note's is all zeros, as memory starts (a NaN's cost the sets'
/// init about 450 bytes of bank 1).
#[derive(Clone, Copy, Debug)]
pub(super) struct Live(u32);

/// What no setting is, a NaN.
const NO_SETTING: u32 = f32::NAN.to_bits();

/// A block's share of a glide: the setting at its ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Move {
    pub from: f32,
    pub to: f32,
}

impl Live {
    /// A fresh note's: its first block takes the setting whole.
    pub const FRESH: Self = Self(0);

    fn of(setting: f32) -> Self {
        Self(setting.to_bits() ^ NO_SETTING)
    }

    /// The setting played, NaN before a note's first block.
    pub fn now(self) -> f32 {
        f32::from_bits(self.0 ^ NO_SETTING)
    }

    /// This block's move toward `setting`, `None` at rest on it.
    #[inline(always)]
    pub fn step(&mut self, setting: f32) -> Option<Move> {
        if self.0 == Self::of(setting).0 {
            return None;
        }
        self.turn(setting)
    }

    /// `step` off its setting: out of line, only a note's first block and
    /// a turned knob come here.
    #[inline(never)]
    fn turn(&mut self, setting: f32) -> Option<Move> {
        let from = self.now();
        if from.is_nan() {
            *self = Self::of(setting);
            return None;
        }
        let left = setting - from;
        let to = if left.abs() <= LIVE_LAND {
            setting
        } else {
            from + LIVE_GLIDE * left
        };
        *self = Self::of(to);
        Some(Move { from, to })
    }
}

/// The loudest a setting has been played at under a note, in 254ths,
/// to the nearest: a byte, so the voice keeps its size.
#[derive(Clone, Copy, Debug)]
pub(super) struct Loudest(u8);

impl Loudest {
    const STEPS: f32 = 254.0;
    /// A fresh note's.
    pub const NONE: Self = Self(0);

    /// `setting` (0..1) is played.
    pub fn played(&mut self, setting: f32) {
        // past 2²³ an f32 is whole, its units in the low byte
        let [steps, ..] = (setting * Self::STEPS + 8_388_608.0).to_le_bytes();
        self.0 = self.0.max(steps);
    }

    /// The loudest, where `setting` is under it by more than its rounding.
    pub fn over(self, setting: f32) -> Option<f32> {
        let loudest = f32::from(self.0) / Self::STEPS;
        (loudest - setting > 1.5 / Self::STEPS).then_some(loudest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::GlideMs;
    use crate::dsp::knobs::coeff;

    /// A loudest setting is over those more than a step under it, never
    /// over itself.
    #[test]
    fn the_loudest_is_over_what_is_under_it() {
        for step in 0..=1_000_u16 {
            let setting = f32::from(step) / 1_000.0;
            let mut loudest = Loudest::NONE;
            loudest.played(setting);
            loudest.played(0.5 * setting);
            assert_eq!(loudest.over(setting), None, "{setting}");
            if let Some(over) = loudest.over(setting - 0.01) {
                assert!((over - setting).abs() < 0.003, "{over} {setting}");
            } else {
                panic!("{setting} hides nothing 0.01 under it");
            }
        }
    }

    /// Its glide is the Part's knobs' 30 ms.
    #[test]
    fn a_live_setting_glides_as_the_knobs_do() {
        let knobs = 1.0 - coeff(GlideMs::KNOB, crate::hw::SAMPLE_RATE);
        assert!((LIVE_GLIDE - knobs).abs() < 1e-4, "{LIVE_GLIDE} {knobs}");
        let mut live = Live::FRESH;
        assert_eq!(live.step(0.2), None, "a first block takes it whole");
        assert_eq!(live.now(), 0.2);
        assert_eq!(live.step(0.2), None);
        // one 7-bit step takes blocks, not one
        let mut blocks = 0;
        while live.step(0.2 + 1.0 / 127.0).is_some() {
            blocks += 1;
        }
        assert!(blocks > 30, "{blocks} blocks");
        assert_eq!(live.now(), 0.2 + 1.0 / 127.0, "it lands");
    }
}
