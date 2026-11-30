// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! RING where its oscillators' steps meet (private #449, ADR 0359), bank
//! 2's whole: `VaEngine::render_ring_steps`, reached through the solos'
//! table. The product of two corrected waves is a corrected product but
//! where both step within two samples: there the two residuals multiply,
//! and locked oscillators step together every time.

use chimera_hal::BLOCK_SIZE;

use super::blep::blep;
use super::combine::{STEPS, Step};
use super::osc::{VarOsc, ZEROS, am, door};
use super::params::VaMode;
use super::stability::JitterScale;
use super::{DUCK_UP, Gain, Lanes, Osc2Run, VaEngine};

/// How near to a ratio of small numbers two pitches are locked, of it: a
/// 30th of a cent.
const LOCK: f32 = 2e-5;

/// The ratio's largest denominator a lock is looked for at.
const LOCK_DENOMINATOR: u8 = 4;

/// `ratio` (OSC 2's pitch over OSC 1's) is one of small numbers: the
/// oscillators' steps keep their places to each other.
fn locked(ratio: f32) -> bool {
    (1..=LOCK_DENOMINATOR).any(|denominator| {
        let turns = ratio * f32::from(denominator);
        let whole = libm::rintf(turns);
        whole >= 1.0 && (turns - whole).abs() <= LOCK * turns
    })
}

/// One oscillator's steps that can meet this block's: the last block's
/// last sample's (slot 0, size 0: none), then this block's in time order,
/// the last sample's at `BLOCK_SIZE`, ended by `Step::end`.
struct Met([Step; STEPS]);

/// Past the last slot a step of this block is first heard in.
const END: usize = BLOCK_SIZE + 2;

impl Met {
    fn of(osc: &VarOsc, carried: Step) -> Self {
        let mut steps = [Step::end(END); STEPS];
        let listed = osc.listed_steps().map(|step| match step.slot {
            0 => Step {
                slot: BLOCK_SIZE,
                ..step
            },
            _ => step,
        });
        for (at, step) in steps
            .iter_mut()
            .zip(core::iter::once(carried).chain(listed))
        {
            *at = step;
        }
        Self(steps)
    }

    fn iter(&self) -> impl Iterator<Item = &Step> {
        self.0.iter().take_while(|step| step.slot < END)
    }
}

/// What a step pair adds to the product at sample `at` (`BLOCK_SIZE`: the
/// next block's first), times both sizes.
#[derive(Clone, Copy)]
struct Fix {
    at: usize,
    product: f32,
}

/// A block's most fixes: two a pair, a pair a listed step (more are left
/// as they are).
const FIXES: usize = 2 * STEPS;

/// A block's fixes.
struct Fixes {
    fixes: [Fix; FIXES],
    len: usize,
}

impl Fixes {
    const NONE: Self = Self {
        fixes: [Fix {
            at: 0,
            product: 0.0,
        }; FIXES],
        len: 0,
    };

    fn push(&mut self, at: usize, product: f32) {
        if let Some(fix) = self.fixes.get_mut(self.len) {
            *fix = Fix { at, product };
            self.len += 1;
        }
    }

    /// Two steps within two samples: the product's one polyBLEP of each
    /// (the later of the two on the other's far side), less what the two
    /// corrected waves' product makes of them.
    fn meet(&mut self, one: &Step, two: &Step) {
        let size = one.d * two.d;
        let (first, last) = (one.slot.min(two.slot), one.slot.max(two.slot));
        // slot 0's own pairs are the last block's
        if last == 0 || last - first > 1 {
            return;
        }
        let (early, late) = (blep(one.t), blep(two.t));
        if first < last {
            let (early, late) = if one.slot < two.slot {
                (early, late)
            } else {
                (late, early)
            };
            self.push(first, -size * early[1] * late[0]);
            return;
        }
        let later = if one.t < two.t { early } else { late };
        self.push(last - 1, size * (later[0] - early[0] * late[0]));
        let naive = early[1] + late[1] + early[1] * late[1];
        self.push(last, size * (later[1] - naive));
    }
}

/// RING's memory across blocks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RingSteps {
    /// Each oscillator's step at the last block's last sample (size 0:
    /// none).
    carried: [Step; 2],
    /// What that step's corrections add to this block's first sample.
    after: [f32; 2],
    /// What the last block's pairs add to this block's first product.
    pending: f32,
    /// The alias gate's baseline: no correction.
    #[cfg(any(test, feature = "test-support"))]
    pub off: bool,
}

/// No step at the last block's end.
const NO_STEP: Step = Step {
    slot: 0,
    t: 0.0,
    d: 0.0,
};

impl RingSteps {
    pub const NEW: Self = Self {
        carried: [NO_STEP; 2],
        after: [0.0; 2],
        pending: 0.0,
        #[cfg(any(test, feature = "test-support"))]
        off: false,
    };

    /// The memory cleared, the test switch kept.
    pub fn reset(&mut self) {
        (self.carried, self.after) = ([NO_STEP; 2], [0.0; 2]);
        self.pending = 0.0;
    }

    /// Both waves' listed steps corrected in place, as their own renders
    /// would, and the pairs that meet.
    fn correct(&mut self, waves: [&mut [f32; BLOCK_SIZE]; 2], oscs: &[VarOsc; 2]) -> Fixes {
        let met = [0, 1].map(|one| Met::of(&oscs[one], self.carried[one]));
        (self.carried, self.after) = ([NO_STEP; 2], [0.0; 2]);
        for ((wave, met), (carried, after)) in waves
            .into_iter()
            .zip(&met)
            .zip(self.carried.iter_mut().zip(&mut self.after))
        {
            for step in met.iter().filter(|step| step.slot > 0) {
                let [before, at] = blep(step.t);
                wave[step.slot - 1] += step.d * before;
                match wave.get_mut(step.slot) {
                    Some(sample) => *sample += step.d * at,
                    None => {
                        *carried = Step { slot: 0, ..*step };
                        *after = step.d * at;
                    }
                }
            }
        }
        let mut fixes = Fixes::NONE;
        for one in met[0].iter() {
            let near = met[1]
                .iter()
                .skip_while(|two| two.slot + 1 < one.slot)
                .take_while(|two| two.slot <= one.slot + 1);
            for two in near {
                fixes.meet(one, two);
            }
        }
        fixes
    }

    /// `fixes` added to RING's block at its lanes and the duck's gain.
    fn apply(&mut self, fixes: &Fixes, out: &mut [f32; BLOCK_SIZE], lanes: &Lanes, gain: Gain) {
        let (from, step, bend) = lanes.norm;
        let lane = |(from, step): (f32, f32), at: f32| from + step * (at + 1.0);
        let mut pending = 0.0;
        let mut add = |at: usize, product: f32| {
            let Some(sample) = out.get_mut(at) else {
                pending += product;
                return;
            };
            let place = at as f32;
            // the operator's chain gain there, its quadratic
            let norm = from + place * step + 0.5 * place * (place - 1.0) * bend;
            let duck = gain.map_or(1.0, |duck| duck[at]);
            *sample += product * lane(lanes.amount, place) * lane(lanes.k, place) * norm * duck;
        };
        add(0, self.pending);
        for fix in &fixes.fixes[..fixes.len] {
            add(fix.at, fix.product);
        }
        self.pending = pending;
    }
}

impl VaEngine {
    /// RING. Its oscillators locked (`locked`), they render naive at their
    /// steps and list them (OSC 2 first, so OSC 1's marks, its wraps and
    /// sub flips, are the block's); each step is corrected here and the
    /// pairs that meet in the product. Else the plain renders, bit for bit.
    #[inline(never)]
    pub fn render_ring_steps(&mut self, out: &mut [f32; BLOCK_SIZE], lanes: &Lanes, gain: Gain) {
        let mid = |(from, step): (f32, f32)| from + step * (BLOCK_SIZE / 2) as f32;
        let lock = locked(mid(lanes.osc[1].inc) / mid(lanes.osc[0].inc));
        #[cfg(any(test, feature = "test-support"))]
        let lock = lock && !self.ring.off;
        let after = self.ring.after;
        let fixes = if lock {
            self.ring_listed(out, lanes);
            self.ring.correct([out, &mut self.osc2], &self.osc)
        } else {
            self.oscs(out, lanes, Osc2Run::Plain);
            (self.ring.carried, self.ring.after) = ([NO_STEP; 2], [0.0; 2]);
            Fixes::NONE
        };
        // the last listing block's last steps
        if after != [0.0; 2] {
            out[0] += after[0];
            self.osc2[0] += after[1];
        }
        match gain {
            Some(duck) => self.operator::<true>(out, lanes, VaMode::Ring, duck),
            None => self.operator::<false>(out, lanes, VaMode::Ring, &DUCK_UP[1]),
        }
        if fixes.len > 0 || self.ring.pending != 0.0 {
            self.ring.apply(&fixes, out, lanes, gain);
        }
    }

    /// Both oscillators' listing renders.
    fn ring_listed(&mut self, out: &mut [f32; BLOCK_SIZE], lanes: &Lanes) {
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
    }
}
