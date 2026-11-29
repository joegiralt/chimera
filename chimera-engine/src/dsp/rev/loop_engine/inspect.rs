// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(any(test, feature = "test-support"))]
use crate::dsp::halfband::HALF;
#[cfg(any(test, feature = "test-support"))]
use crate::dsp::reverb::EngineKnobs;

#[cfg(any(test, feature = "test-support"))]
use super::super::arena::ReverbArena;
use super::layout::Layout;
#[cfg(any(test, feature = "test-support"))]
use super::tap_off;
use super::{DIFF, LoopEngine, TAPS, TapCount};

impl<const L: usize, const S: usize> LoopEngine<L, S>
where
    Self: Layout<L, S>,
{
    /// The SMEAR offsets the next block reads its two smeared allpasses
    /// short by, (start, end) in ring samples: `D·(1 + x)`, each held to
    /// twice its loop's cap.
    pub fn set_smear(&mut self, s: [(f32, f32); 2]) {
        self.smear = s;
    }

    /// Step `step` ring samples a crossfade from now on: the slap a 5 ms
    /// step avoids, for the no-slap test to hear.
    #[cfg(any(test, feature = "test-support"))]
    pub fn coarse_steps(&mut self, step: u16) {
        self.coarse = step;
    }

    /// The eased values' targets as cached: TONE's and the damper's
    /// coefficients, and each stage's gain (tests: a stale cache).
    #[cfg(any(test, feature = "test-support"))]
    pub fn targets(&self) -> (f32, f32, [[f32; S]; L]) {
        (self.t_ta, self.t_da, self.t_g)
    }

    /// The i16 lines' shared write head: a line's slot i of `regions`
    /// sits at (head + i) mod `SLOTS` (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn head(&self) -> usize {
        self.h as usize
    }

    /// The SMEAR offsets the last block read by, as held.
    pub fn smear(&self) -> [(f32, f32); 2] {
        self.smear
    }

    /// The stage delays, landed.
    pub fn delays(&self) -> [[u16; S]; L] {
        self.at
    }

    /// The diffuser's allpasses, landed.
    pub fn diffuser(&self) -> [u16; DIFF] {
        self.dif_at
    }

    /// Each side's tap offsets as they play now, ring samples behind
    /// their lines' writes (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn tap_offsets(&self) -> [[usize; TAPS]; 2] {
        core::array::from_fn(|sd| {
            core::array::from_fn(|q| {
                let t = Self::TAPS[sd][q];
                tap_off(t.at, self.at[t.lp][t.stage])
            })
        })
    }

    /// Each tap's weight this block: its sign, ×¾, × DENSITY's fade.
    pub fn tap_weights(&self) -> [[f32; TAPS]; 2] {
        Self::weights_at(TapCount(self.taps))
    }

    /// DENSITY's taps a side as they play (eased).
    pub fn taps(&self) -> f32 {
        self.taps
    }

    /// PRE-DLY, landed.
    pub fn predelay(&self) -> u16 {
        self.pre_at
    }

    /// The crossfade running: the stage delays from and to, and PRE-DLY's.
    #[expect(
        clippy::type_complexity,
        reason = "a door's or test probe's signature, spelled once where it is used"
    )]
    pub fn crossfade(&self) -> Option<([[u16; S]; L], [[u16; S]; L], (u16, u16))> {
        (self.left > 0).then_some((self.at, self.to, (self.pre_at, self.pre_to)))
    }

    /// Whether a length still moves toward the knobs.
    pub fn moving(&self) -> bool {
        self.left > 0
            || self.at != self.goal
            || self.dif_at != self.dif_goal
            || self.pre_at != self.pre_goal
    }

    /// `run` with its i16 lines as `lines`' floats (unquantised), and the
    /// re-entry clips off unless `clipped`: the level plan's references.
    #[cfg(any(test, feature = "test-support"))]
    #[expect(
        clippy::too_many_arguments,
        reason = "a reference model: one argument per parameter of the model it checks"
    )]
    pub fn run_reference(
        &mut self,
        arena: &mut ReverbArena,
        lines: Option<&mut [f32]>,
        clipped: bool,
        u: &[f32; HALF],
        k: &EngineKnobs,
        l: &mut [f32; HALF],
        r: &mut [f32; HALF],
    ) {
        let (lo, f, _) = arena.split(Self::SLOTS, Self::FSLOTS);
        match (lines, clipped) {
            (Some(x), true) => self.block::<[f32], true>(x, f, u, k, l, r),
            (Some(x), false) => self.block::<[f32], false>(x, f, u, k, l, r),
            (None, true) => self.block::<[i16], true>(lo, f, u, k, l, r),
            (None, false) => self.block::<[i16], false>(lo, f, u, k, l, r),
        }
    }
}
