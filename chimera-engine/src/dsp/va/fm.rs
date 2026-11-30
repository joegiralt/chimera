// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! FM's render (private #601, #650), bank 2's whole: `VaEngine::render_fm`
//! reached through the solos' table (`osc::solo::through_whole`).

use chimera_hal::BLOCK_SIZE;

use super::combine::Step;
use super::osc::{JUMP, NO_WRAP, TRI, ZEROS, door};
use super::params::VaMode;
use super::stability::JitterScale;
use super::{DUCK_UP, Gain, Lanes, VaEngine, jitter_draw};
use crate::dsp::clampf;
use crate::dsp::ease::step_of;

/// Half a sample: a sample's rate is the modulator's value, held over the
/// sample, so the modulator plays as if half a sample earlier.
const HOLD: f32 = 0.5;

/// Where a step listed at `(slot, t)` (`VarOsc::listed_steps`) turns OSC
/// 1's rate: `HOLD` earlier, `BLOCK_SIZE` for the next block's first slot.
fn held_at(step: Step) -> (usize, f32) {
    let ago = step.t + HOLD;
    match step.slot {
        0 if ago <= 1.0 => (BLOCK_SIZE, ago),
        0 => (BLOCK_SIZE - 1, ago - 1.0),
        slot if ago <= 1.0 => (slot, ago),
        slot => (slot - 1, ago - 1.0),
    }
}

/// The mark `at` (a step's, or none) with a step `size` `ago` samples ago
/// added: one step, at their step-weighted time.
fn marked(at: [f32; 2], ago: f32, size: f32) -> [f32; 2] {
    let (held, sum) = (at[1], at[1] + size);
    if at[0] >= JUMP || sum == 0.0 {
        return [JUMP - 1.0 - ago, size];
    }
    let mean = ((JUMP - 1.0 - at[0]) * held + ago * size) / sum;
    [JUMP - 1.0 - clampf(mean, 0.0, 1.0), sum]
}

impl VaEngine {
    /// OSC 2, at unit peak times the index `ix` (from, to), drives OSC 1's
    /// read rate `inc·(1 + I·b)` through zero; the operator plays OSC 1
    /// alone. A continuous OSC 2 (sine, triangle) plays plain. A stepped
    /// one (WAVE past the triangle) is naive at its steps, each marked for
    /// OSC 1, which turns its rate there (`door::jump`): the edges on each
    /// side timed at their own rate, the slope's corner a BLAMP. The marks
    /// are PHASE's (ADR 0160), `HOLD` earlier.
    #[inline(never)]
    pub fn render_fm(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        lanes: &Lanes,
        gain: Gain,
        ix: (f32, f32),
    ) {
        let Self {
            osc: [o1, o2],
            stab,
            jit,
            osc2: wave2,
            marks: mk,
            pm_step,
            ..
        } = self;
        let js = JitterScale::new(lanes.d);
        let (w0, dw) = lanes.osc[1].wave;
        let stepped = w0.max(w0 + dw * BLOCK_SIZE as f32) > TRI;
        if stepped {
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
        } else {
            o2.render::<BLOCK_SIZE, false, false, false, false>(
                wave2,
                mk,
                &lanes.osc[1],
                &mut jit[1],
                &mut jitter_draw(stab, JitterScale::new(lanes.d)),
                &ZEROS,
                (0.0, 0.0),
            );
        }
        let per_peak = 1.0 / lanes.pk.b;
        let (x0, dx) = (ix.0 * per_peak, step_of(ix, BLOCK_SIZE) * per_peak);
        let mut x = x0;
        for sample in wave2.iter_mut() {
            x += dx;
            *sample *= x;
        }
        let osc1 = if stepped {
            let carry = core::mem::replace(pm_step, [NO_WRAP; 2]);
            for step in o2.listed_steps() {
                mk[step.slot] = [NO_WRAP; 2];
            }
            mk[0] = carry;
            for step in o2.listed_steps() {
                let (slot, ago) = held_at(step);
                let at = match mk.get_mut(slot) {
                    Some(at) => {
                        // `m` is the rate after the step
                        if ago < HOLD {
                            wave2[slot] += (x0 + dx * (slot + 1) as f32) * step.d;
                        }
                        at
                    }
                    None => &mut *pm_step,
                };
                *at = marked(*at, ago, step.d);
            }
            o1.set_pm_scale((x0, dx));
            door::osc1_phase
        } else {
            *pm_step = [NO_WRAP; 2];
            door::osc1_mod
        };
        osc1(
            o1,
            out,
            mk,
            &lanes.osc[0],
            &mut jit[0],
            stab,
            js,
            wave2,
            (1.0, 0.0),
        );
        #[cfg(any(test, feature = "test-support"))]
        {
            self.backwards = self.osc2.iter().any(|&v| v < -1.0);
        }
        match gain {
            Some(duck) => self.operator::<true>(out, lanes, VaMode::Fm, duck),
            None => self.operator::<false>(out, lanes, VaMode::Fm, &DUCK_UP[1]),
        }
    }
}
