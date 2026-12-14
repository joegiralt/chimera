// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! VA billed by its note (ADR 0405). An oscillator's corrections come
//! once a wrap, so a voice costs more the higher it plays: `mode_cost`
//! bills a MODE at its lowest notes and `climbed` adds what the unit read
//! over that in the band a voice's reach falls in, as a formant Sound's
//! spans are billed (`HighNote`, ADR 0131).

use super::{VaEngine, VaMode, VaParams};
use crate::addr::{BlockRef, ParamAddr};
use crate::dsp::Hz;
use crate::hw::Cost;
use crate::modulation::ModState;

/// The bands' tops, the highest notes of the unit's rows (twelve voices
/// a semitone apart from notes 48, 72, 96 and 108): B3, B5, B7, B8. The
/// last band runs on up.
const BANDS: usize = 5;
const TOPS: [f32; BANDS - 1] = [top_hz(59.0), top_hz(83.0), top_hz(107.0), top_hz(119.0)];

/// A band's top in Hz, a hundredth of a semitone up: `HighNote`'s
/// `fast_exp2` lands within 0.1 cent.
const fn top_hz(note: f32) -> f32 {
    440.0 * crate::dsp::algo::math::exp2((note - 68.99) / 12.0)
}

/// What a MODE costs over its lowest notes' bill in each band, cycles a
/// sample: off WAVE's anchors at AMOUNT 1, the costliest added voice of
/// each row over the row from note 48's, up to 5 (the top band down to
/// 5), so every band keeps the room the top voice's bill has (rev V at
/// 480 MHz, 2026-12-14, ROUTING bench `VA MODE`; MIX `VA OFF NOTE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Climb([u32; BANDS]);

impl Climb {
    pub(super) const fn of(mode: VaMode) -> Climb {
        Climb(match mode {
            VaMode::Mix => [0, 15, 35, 55, 75],
            VaMode::Sync => [0, 15, 35, 65, 85],
            VaMode::Ring => [0, 15, 30, 65, 70],
            VaMode::Xor => [0, 20, 20, 45, 80],
            VaMode::Bits => [0, 15, 25, 65, 80],
            VaMode::Fm => [0, 30, 65, 90, 105],
            VaMode::LoopFm => [0, 10, 20, 25, 25],
            VaMode::Am => [0, 25, 65, 80, 120],
            VaMode::Max => [0, 20, 30, 55, 80],
            VaMode::SoftSync => [0, 15, 45, 110, 140],
            VaMode::Phase => [0, 25, 40, 80, 100],
        })
    }

    /// The band's that holds `reach`.
    fn at(self, reach: Hz) -> Cost {
        let [first, second, third, fourth, top] = self.0;
        let [to_first, to_second, to_third, to_fourth] = TOPS;
        let hz = reach.get();
        Cost(if hz <= to_first {
            first
        } else if hz <= to_second {
            second
        } else if hz <= to_third {
            third
        } else if hz <= to_fourth {
            fourth
        } else {
            top
        })
    }

    /// The top band's: what `VaEngine::mode_cost` takes off the top
    /// voice's bill.
    pub(super) const fn top(self) -> Cost {
        let [.., top] = self.0;
        Cost(top)
    }
}

impl VaEngine {
    /// A voice of `mode` reaching `reach`: its band's climb.
    pub fn climbed(mode: VaMode, reach: Hz) -> Cost {
        Climb::of(mode).at(reach)
    }

    /// A MODE's climb to the top band: what `mode_cost` takes off the top
    /// voice's bill.
    pub const fn climb_top(mode: VaMode) -> Cost {
        Climb::of(mode).top()
    }

    /// Semitones the higher oscillator sits over the note, its CRSE and
    /// FINE; `None` with a route into either of any oscillator, which
    /// reaches every band.
    pub fn tuned_up(va: &VaParams, mods: &ModState) -> Option<f32> {
        let routed = [
            VaParams::CRSE1,
            VaParams::FINE1,
            VaParams::CRSE2,
            VaParams::FINE2,
        ]
        .into_iter()
        .any(|param| mods.moves_addr(ParamAddr::new(BlockRef::Va, param)));
        if routed {
            return None;
        }
        let tuned = va.coarse.iter().zip(va.fine);
        Some(
            tuned
                .map(|(&coarse, fine)| f32::from(coarse) + fine / 100.0)
                .fold(f32::MIN, f32::max),
        )
    }
}
