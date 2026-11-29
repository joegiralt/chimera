// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(any(test, feature = "test-support"))]
use core::ops::Range;

#[cfg(any(test, feature = "test-support"))]
use crate::dsp::halfband::HALF;
#[cfg(any(test, feature = "test-support"))]
use crate::dsp::reverb::EngineKnobs;

#[cfg(any(test, feature = "test-support"))]
use super::super::arena::ReverbArena;
use super::Room;
#[cfg(any(test, feature = "test-support"))]
use super::layout::{FSLOTS, HEADS, SLOTS};
#[cfg(any(test, feature = "test-support"))]
use super::tables::DELAY;
use super::tables::taps_at;

impl Room {
    /// The SMEAR offsets the next block reads its four smeared allpasses
    /// short by, (start, end) in ring samples: `D·(1 + x)`, each held to
    /// twice its loop's cap.
    pub fn set_smear(&mut self, s: [(f32, f32); 4]) {
        self.smear = s;
    }

    /// The SMEAR offsets the last block read by, as held.
    pub fn smear(&self) -> [(f32, f32); 4] {
        self.smear
    }

    /// GRAIN off from now on (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn grain_off(&mut self) {
        self.no_grain = true;
    }

    /// GRAIN's envelope, ring LSBs (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn grain_env(&self) -> f32 {
        self.env
    }

    /// Step `step` ring samples a crossfade from now on (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn coarse_steps(&mut self, step: u16) {
        self.coarse = step;
    }

    /// The send into loop `l` (0–3) alone, past the diffuser, through
    /// stage allpasses of g 0, from now on (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn probe_loop(&mut self, l: u8) {
        self.probe = l + 1;
    }

    /// The cached targets: TONE's and the damper's coefficients, and each
    /// stage's gain (tests: a stale cache).
    #[cfg(any(test, feature = "test-support"))]
    pub fn targets(&self) -> (f32, f32, (f32, f32), [[f32; 2]; 4]) {
        (self.t_ta, self.t_da, self.t_cs, self.t_g)
    }

    /// The i16 lines' shared write head (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn head(&self) -> usize {
        self.h as usize
    }

    /// Line (`l`, `s`)'s slots from the head: what it wrote in its last
    /// `len + 2` samples (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn line(l: usize, s: usize) -> Range<usize> {
        let w = HEADS.delay[l][s];
        w + 1 - (DELAY[l][s] + 2)..w + 1
    }

    /// The i16 regions a level-plan test reads, from the head: PRE and the
    /// stage delays (PRE's own head slot left out).
    #[cfg(any(test, feature = "test-support"))]
    pub fn regions() -> [Range<usize>; 2] {
        [0..HEADS.pre, HEADS.pre + 1..HEADS.delay[3][1]]
    }

    /// The stage delays, landed.
    pub fn delays(&self) -> [[u16; 2]; 4] {
        self.at
    }

    /// The taps' reads, landed and crossfading to, [side][j].
    pub fn taps(&self) -> ([[u16; 8]; 2], [[u16; 8]; 2]) {
        (taps_at(&self.at), taps_at(&self.to))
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
    pub fn crossfade(&self) -> Option<([[u16; 2]; 4], [[u16; 2]; 4], (u16, u16))> {
        (self.left > 0).then_some((self.at, self.to, (self.pre_at, self.pre_to)))
    }

    /// Whether a length still moves toward the knobs.
    pub fn moving(&self) -> bool {
        self.left > 0 || self.at != self.goal || self.pre_at != self.pre_goal
    }

    /// `run` without GRAIN, with its i16 lines as `lines`' floats
    /// (unquantised), and the re-entry clips off unless `clipped`: the level
    /// plan's references.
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
        let (lo, f, _) = arena.split(SLOTS, FSLOTS);
        match (lines, clipped) {
            (Some(x), true) => self.block::<[f32], true>(x, f, u, k, l, r),
            (Some(x), false) => self.block::<[f32], false>(x, f, u, k, l, r),
            (None, true) => self.block::<[i16], true>(lo, f, u, k, l, r),
            (None, false) => self.block::<[i16], false>(lo, f, u, k, l, r),
        }
    }
}
