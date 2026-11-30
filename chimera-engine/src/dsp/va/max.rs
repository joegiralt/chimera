// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! MAX corrected at its oscillators' steps (private #672), bank 2's whole:
//! `VaEngine::render_max_steps`, reached through the solos' table. Both
//! oscillators render naive at their steps and list them, the operator and
//! its kinks (`MaxKink`) run as ever, and each step's jump of the *output*
//! (polyBLEP) and of its slope (polyBLAMP) is added to the two samples
//! around it: work only where a step is, none a sample. AM's corrector
//! (ADR 0321) is the dense form of the same rule.

use chimera_hal::BLOCK_SIZE;

use super::combine::{STEPS, Step, Steps, max_gain};
use super::osc::{VarOsc, ZEROS, am, door};
use super::params::VaMode;
use super::stability::JitterScale;
use super::{DUCK_UP, Gain, Lanes, VaEngine};

/// An oscillator's naive block and its steps in time order, the last
/// sample's at `BLOCK_SIZE`, ended by `Step::end`.
struct Listed<'a> {
    wave: &'a [f32; BLOCK_SIZE],
    steps: Steps,
}

/// Past the last slot a step of this block is first heard in.
const END: usize = BLOCK_SIZE + 1;

impl<'a> Listed<'a> {
    fn new(wave: &'a [f32; BLOCK_SIZE], osc: &VarOsc) -> Self {
        let mut steps = [Step::end(END); STEPS];
        for (at, step) in steps.iter_mut().zip(osc.listed_steps()) {
            let slot = if step.slot == 0 {
                BLOCK_SIZE
            } else {
                step.slot
            };
            *at = Step { slot, ..step };
        }
        Self { wave, steps }
    }

    /// The wave `ago` samples before slot `slot` (at least 1) and its slope a
    /// sample, its own step `size` there left out: between the samples
    /// around it, or, where the second is the next block's, on past the
    /// last two.
    #[inline(always)]
    fn at(&self, slot: usize, ago: f32, size: f32) -> (f32, f32) {
        let before = self.wave[(slot - 1) % BLOCK_SIZE];
        let slope = if slot < BLOCK_SIZE {
            self.wave[slot] - size - before
        } else {
            self.end_slope()
        };
        (before + (1.0 - ago) * slope, slope)
    }

    /// The slope over the block's last two samples, less a step between
    /// them.
    #[cold]
    #[inline(never)]
    fn end_slope(&self) -> f32 {
        let stepped = self
            .steps
            .iter()
            .find(|step| step.slot == BLOCK_SIZE - 1)
            .map_or(0.0, |step| step.d);
        self.wave[BLOCK_SIZE - 1] - self.wave[BLOCK_SIZE - 2] - stepped
    }
}

/// What a step of one wave by `size`, `gap` over the other there and
/// `turn` its slope over the other's, does to MAX's output
/// `h·(a + b + x·|a − b|)`: its step, and its slope's jump where the larger
/// changes.
#[inline(always)]
fn jump(size: f32, gap: f32, turn: f32, (half, bent): (f32, f32)) -> (f32, f32) {
    let now = gap + size;
    let step = half * size + bent * (now.abs() - gap.abs());
    let bend = if (gap < 0.0) == (now < 0.0) {
        0.0
    } else {
        // |a − b|'s slope turns from −sign to +sign of the new gap
        2.0f32.copysign(now) * turn * bent
    };
    (step, bend)
}

/// The corrector's memory across blocks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MaxSteps {
    /// What the last block's steps add to this block's first two samples,
    /// before the chain gain.
    pending: [f32; 2],
    /// The last block's last sample's steps land in this block's first.
    stepped: bool,
    /// The alias gate's baseline: no correction.
    #[cfg(any(test, feature = "test-support"))]
    pub off: bool,
}

impl MaxSteps {
    pub const NEW: Self = Self {
        pending: [0.0; 2],
        stepped: false,
        #[cfg(any(test, feature = "test-support"))]
        off: false,
    };

    /// The memory cleared, the test switch kept.
    pub fn reset(&mut self) {
        (self.pending, self.stepped) = ([0.0; 2], false);
    }

    /// The block's samples a listed step lands in, a bit each
    /// (`MaxKink::step`).
    fn landings(&mut self, oscs: &[VarOsc; 2]) -> u64 {
        let mut slots = 0u64;
        for step in oscs.iter().flat_map(VarOsc::listed_steps) {
            slots |= 1 << (step.slot % BLOCK_SIZE);
        }
        // slot 0 is the next block's
        let first = core::mem::replace(&mut self.stepped, slots & 1 == 1);
        (slots & !1) | u64::from(first)
    }

    /// Both oscillators' steps' corrections added to MAX's block `out`
    /// (one sample late, the kinks' hold) at its chain gain and the duck's.
    #[inline(always)]
    fn correct<const DUCKED: bool>(
        &mut self,
        waves: [&Listed<'_>; 2],
        out: &mut [f32; BLOCK_SIZE],
        lanes: &Lanes,
        ducking: &[f32; BLOCK_SIZE],
    ) {
        #[cfg(any(test, feature = "test-support"))]
        if self.off {
            return;
        }
        let (from, step, bend) = lanes.norm;
        let mut pending = [0.0f32; 2];
        let duck = |at: usize| if DUCKED { ducking[at] } else { 1.0 };
        for (at, fix) in self.pending.into_iter().enumerate() {
            out[at] += fix * from * duck(at);
        }
        for (own, other, ties) in [(waves[0], waves[1], true), (waves[1], waves[0], false)] {
            let mut near = 0;
            for &Step {
                slot,
                t: ago,
                d: size,
            } in &own.steps
            {
                if slot == END {
                    break;
                }
                while other.steps[near % STEPS].slot < slot {
                    near += 1;
                }
                // the other's step in the same sample, past if it came
                // first (at one instant OSC 2's does)
                let met = &other.steps[near % STEPS];
                let (met, past) = if met.slot == slot {
                    let first = met.t > ago || (ties && met.t == ago);
                    (met.d, if first { met.d } else { 0.0 })
                } else {
                    (0.0, 0.0)
                };
                let (value, slope) = own.at(slot, ago, size);
                let (under, under_slope) = other.at(slot, ago, met);
                let place = slot as f32;
                let x = lanes.amount.0 + lanes.amount.1 * (place + 1.0);
                let half = max_gain(x);
                let gap = value - (under + past);
                let (y, bend6) = jump(size, gap, slope - under_slope, (half, half * x));
                // the BLEP's and the BLAMP's residuals (`blep`)
                let (step2, slope6, rest) = (0.5 * y, bend6 * (1.0 / 6.0), 1.0 - ago);
                let fixes = [
                    ago * ago * (step2 + slope6 * ago),
                    rest * rest * (slope6 * rest - step2),
                ];
                let norm = from + place * step + 0.5 * place * (place - 1.0) * bend;
                if slot < BLOCK_SIZE - 1 {
                    out[slot] += fixes[0] * norm * duck(slot);
                    out[slot + 1] += fixes[1] * norm * duck(slot + 1);
                } else if slot < BLOCK_SIZE {
                    out[slot] += fixes[0] * norm * duck(slot);
                    pending[0] += fixes[1];
                } else {
                    pending[0] += fixes[0];
                    pending[1] += fixes[1];
                }
            }
        }
        self.pending = pending;
    }
}

impl VaEngine {
    /// MAX: both oscillators naive at their steps and listing them (OSC 2
    /// first, so OSC 1's marks, its wraps and sub flips, are the block's),
    /// its kinks as ever, its steps' jumps after.
    #[inline(never)]
    pub fn render_max_steps(&mut self, out: &mut [f32; BLOCK_SIZE], lanes: &Lanes, gain: Gain) {
        let Self {
            osc: [o1, o2],
            stab,
            jit,
            osc2: wave2,
            marks: mk,
            ..
        } = self;
        let js = JitterScale::new(lanes.d);
        door::osc2_steps(
            o2,
            wave2,
            mk,
            &lanes.osc[1],
            &mut jit[1],
            stab,
            js,
            &ZEROS,
            (0.0, 0.0),
        );
        am::osc1_steps(o1, out, mk, &lanes.osc[0], &mut jit[0], stab, js);
        #[cfg(any(test, feature = "test-support"))]
        {
            self.played = [Some(super::Played::Pair); 2];
        }
        let stepped = self.max_steps.landings(&self.osc);
        // the operator writes over OSC 1's block
        let wave1 = *out;
        match gain {
            Some(duck) => self.operator_in::<true, false>(out, lanes, VaMode::Max, duck, stepped),
            None => self.operator_in::<false, false>(out, lanes, VaMode::Max, &DUCK_UP[1], stepped),
        }
        let one = Listed::new(&wave1, &self.osc[0]);
        let two = Listed::new(&self.osc2, &self.osc[1]);
        match gain {
            Some(duck) => self
                .max_steps
                .correct::<true>([&one, &two], out, lanes, duck),
            None => self
                .max_steps
                .correct::<false>([&one, &two], out, lanes, &DUCK_UP[1]),
        }
    }
}
