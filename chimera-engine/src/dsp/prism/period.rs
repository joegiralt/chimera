// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A recipe loop's period, built at note-on for the note's own sounding
//! pitch (ADR 0412): a vowel keeps its formants in place at every note and
//! no harmonic passes `TOP_HZ`. One inverse FFT per build.

use super::convert::trunc_i16;
use super::ifft::{self, inverse};

pub const PERIOD_LEN: usize = ifft::LEN;
/// One period and a guard sample (`period[0]` again), as ALGO's tables.
pub type Period = [i16; PERIOD_LEN + 1];

const TOP_HZ: f32 = 20_000.0;
/// `PERIOD_LEN / 2 - 1`: every bin below Nyquist.
const MOST_HARMONICS: u16 = 127;

/// A formant: a Gaussian bump in the spectrum.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Formant {
    pub hz: f32,
    pub width_hz: f32,
    pub gain: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoopRecipe {
    /// (harmonic, level) pairs.
    Harmonics(&'static [(u8, f32)]),
    /// Every harmonic weighted by the formants at its frequency.
    Vowel(&'static [Formant]),
}

/// A bell's ring: odd-leaning partials that read as glass over a strike.
pub const RING: LoopRecipe = LoopRecipe::Harmonics(&[(1, 1.0), (3, 0.5), (4, 0.35), (7, 0.2)]);
/// An electric piano's soft body.
pub const KEYS: LoopRecipe = LoopRecipe::Harmonics(&[(1, 1.0), (2, 0.25), (3, 0.06)]);
/// A thin high shimmer.
pub const RING_HIGH: LoopRecipe = LoopRecipe::Harmonics(&[(1, 1.0), (3, 0.3)]);
/// Textbook averages for an adult voice, retuned by ear.
pub const VOWEL_AH: LoopRecipe = LoopRecipe::Vowel(&[
    Formant {
        hz: 730.0,
        width_hz: 80.0,
        gain: 1.0,
    },
    Formant {
        hz: 1_090.0,
        width_hz: 90.0,
        gain: 0.5,
    },
    Formant {
        hz: 2_440.0,
        width_hz: 120.0,
        gain: 0.25,
    },
]);
pub const VOWEL_OO: LoopRecipe = LoopRecipe::Vowel(&[
    Formant {
        hz: 300.0,
        width_hz: 60.0,
        gain: 1.0,
    },
    Formant {
        hz: 870.0,
        width_hz: 80.0,
        gain: 0.4,
    },
    Formant {
        hz: 2_240.0,
        width_hz: 120.0,
        gain: 0.15,
    },
]);

fn level_at(recipe: &LoopRecipe, harmonic: usize, hz: f32) -> f32 {
    match recipe {
        LoopRecipe::Harmonics(pairs) => pairs
            .iter()
            .filter(|(number, _)| usize::from(*number) == harmonic)
            .map(|(_, level)| level)
            .sum(),
        LoopRecipe::Vowel(formants) => formants
            .iter()
            .map(|formant| {
                let away = (hz - formant.hz) / formant.width_hz;
                formant.gain * libm::expf(-(away * away))
            })
            .sum(),
    }
}

/// How far over its built pitch a note may climb, a ratio of at least 1:
/// a period built with it holds no harmonic that would pass `TOP_HZ` at
/// the top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Headroom(f32);

impl Headroom {
    /// The note plays at the pitch it was built for.
    pub const NONE: Headroom = Headroom(1.0);

    /// `cents` over the built pitch; none below it.
    pub fn cents(cents: f32) -> Headroom {
        // powf, not exp2f: out of line already, where exp2f inlines.
        Headroom(libm::powf(2.0, cents.max(0.0) / 1_200.0))
    }
}

/// Builds `recipe`'s period for a note sounding at `sounding_hz` into `out`,
/// its harmonics weighted there and kept only if they stay under `TOP_HZ`
/// with `headroom` over it; scaled to a peak of 32,767 (silence if no
/// harmonic fits).
pub fn build(recipe: &LoopRecipe, sounding_hz: f32, headroom: Headroom, out: &mut Period) {
    #[cfg(any(test, feature = "test-support"))]
    counted::add();
    let top_hz = TOP_HZ / headroom.0;
    let mut re = [0.0f32; PERIOD_LEN];
    let mut im = [0.0f32; PERIOD_LEN];
    for harmonic in 1..=MOST_HARMONICS {
        let hz = f32::from(harmonic) * sounding_hz;
        if hz >= top_hz || !hz.is_finite() {
            break;
        }
        // −i·a/2 at k and +i·a/2 at N − k sum to a·sin(2πkn/N).
        let half = 0.5 * level_at(recipe, usize::from(harmonic), hz);
        let (above, below) = (usize::from(harmonic), PERIOD_LEN - usize::from(harmonic));
        for (bin, value) in [(above, -half), (below, half)] {
            if let Some(slot) = im.get_mut(bin) {
                *slot = value;
            }
        }
    }
    inverse(&mut re, &mut im);
    let peak = re
        .iter()
        .fold(0.0f32, |most, sample| most.max(sample.abs()));
    let scale = if peak > 0.0 { 32_767.0 / peak } else { 0.0 };
    for (slot, sample) in out.iter_mut().zip(re.iter()) {
        *slot = trunc_i16(libm::roundf(sample * scale));
    }
    let [first, .., guard] = out;
    *guard = *first;
}

/// The builds this thread has run: the tests' block model counts each.
#[cfg(any(test, feature = "test-support"))]
pub mod counted {
    extern crate std;
    use core::cell::Cell;
    std::thread_local!(static BUILDS: Cell<u32> = const { Cell::new(0) });

    pub(super) fn add() {
        BUILDS.with(|builds| builds.set(builds.get().wrapping_add(1)));
    }

    pub fn builds() -> u32 {
        BUILDS.with(Cell::get)
    }
}
