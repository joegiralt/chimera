// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::reverb::ReverbType;
use crate::hw::Cost;

/// Each TYPE's REV row, cycles a sample: QUAD's bus row, the others it plus
/// the bench's extra over QUAD (GATE 96, REVERSE 112, ROOM 193, HALL 201,
/// BLOOM 206).
// measured 2026-10-09, bench, rev V at 480 MHz
pub const fn bench_cost(t: ReverbType) -> Cost {
    Cost(match t {
        ReverbType::Quad => 73,
        ReverbType::Gate => 169,
        ReverbType::Reverse => 185,
        ReverbType::Room => 266,
        ReverbType::Hall => 274,
        ReverbType::Bloom => 279,
    })
}

/// What a TYPE costs over QUAD, whose row `FxBus::COST` already holds: the
/// voice budget reserves it.
pub const fn extra_cost(t: ReverbType) -> Cost {
    Cost(bench_cost(t).0 - bench_cost(ReverbType::Quad).0)
}

/// What a TYPE switch's worst block costs over both TYPEs' extras: the
/// bench's REV SWITCH MAX (461,742 cycles) less STRESS's QUAD block
/// (433,347), a sample's share, less HALL's and BLOOM's extras then (188 + 194;
/// now 201 + 206, so 62 is a little over).
pub const SWITCH_COST: Cost = Cost(62);

/// Blocks a switch bills both TYPEs: its three phases and two to spare.
pub const SWITCH_BILLED: u8 = FADE_BLOCKS + CLEAR_BLOCKS + FADE_BLOCKS + 2;

/// The reverb's reserve from the voice budget, one `step` a block: the set
/// TYPE's extra over QUAD, and while a switch runs (the old TYPE fading out
/// beside the new, the clear) both extras and the switch's own, so the
/// allocator sheds a voice rather than run the block past its budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RevBill {
    from: ReverbType,
    to: ReverbType,
    left: u8,
}

impl RevBill {
    pub const fn new() -> Self {
        Self {
            from: ReverbType::Quad,
            to: ReverbType::Quad,
            left: 0,
        }
    }

    /// This block's reserve for the set TYPE `set`.
    pub fn step(&mut self, set: ReverbType) -> Cost {
        if set != self.to {
            // A switch on a switch: the costlier of the two still running.
            if self.left == 0 || extra_cost(self.to) > extra_cost(self.from) {
                self.from = self.to;
            }
            self.to = set;
            self.left = SWITCH_BILLED;
        }
        if self.left == 0 {
            return extra_cost(self.to);
        }
        self.left -= 1;
        extra_cost(self.from) + extra_cost(self.to) + SWITCH_COST
    }
}

impl Default for RevBill {
    fn default() -> Self {
        Self::new()
    }
}

/// Blocks each fade of the switch takes: 20 ms at 48 kHz.
pub const FADE_BLOCKS: u8 = 15;

/// Blocks CLEAR takes, a quarter of the arena each: no block costs more
/// than the engine work it replaces.
pub const CLEAR_BLOCKS: u8 = 4;

/// Blocks a phase has left, 1..=`N`: a ramp can't run past either end.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Left<const N: u8>(u8);

impl<const N: u8> Left<N> {
    /// The phase's first block.
    pub const FULL: Self = Self(N);

    /// `n` blocks left, if `n` is 1..=`N`.
    pub const fn new(n: u8) -> Option<Self> {
        if n >= 1 && n <= N {
            Some(Self(n))
        } else {
            None
        }
    }

    pub const fn get(self) -> u8 {
        self.0
    }

    /// Blocks of the phase already run, 0..`N`.
    pub const fn done(self) -> u8 {
        N - self.0
    }

    /// One block on; `None` past the last.
    const fn next(self) -> Option<Self> {
        Self::new(self.0 - 1)
    }
}

/// Where a TYPE switch is: the phase the next block runs. Zero bytes are
/// `Running`.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchPhase {
    Running,
    /// The old TYPE on its latched knobs, its return ramping to 0: `left`
    /// blocks of it, the ramp at `left / FADE_BLOCKS`.
    FadeOut {
        left: Left<FADE_BLOCKS>,
    },
    /// No engine, the return exactly 0: quarter `left.done()` of the arena
    /// zeroed; with the last, the state and the half-bands.
    Clear {
        left: Left<CLEAR_BLOCKS>,
    },
    /// The new TYPE, fresh, its return ramping from 0: `left` blocks of it.
    FadeIn {
        left: Left<FADE_BLOCKS>,
    },
}

impl SwitchPhase {
    /// This block's return ramp `(from, to)`; `None` without one.
    pub(crate) fn gains(self) -> Option<(f32, f32)> {
        let g = |n: u8| f32::from(n) / f32::from(FADE_BLOCKS);
        match self {
            Self::FadeOut { left } => Some((g(left.get()), g(left.get() - 1))),
            Self::FadeIn { left } => Some((g(left.done()), g(left.done() + 1))),
            Self::Running | Self::Clear { .. } => None,
        }
    }

    pub(super) fn next(self) -> Self {
        match self {
            Self::Running => Self::Running,
            Self::FadeOut { left } => left
                .next()
                .map_or(Self::Clear { left: Left::FULL }, |left| Self::FadeOut {
                    left,
                }),
            Self::Clear { left } => left
                .next()
                .map_or(Self::FadeIn { left: Left::FULL }, |left| Self::Clear {
                    left,
                }),
            Self::FadeIn { left } => left
                .next()
                .map_or(Self::Running, |left| Self::FadeIn { left }),
        }
    }
}
