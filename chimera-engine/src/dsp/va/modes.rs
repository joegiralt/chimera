// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::BLOCK_SIZE;

#[cfg(any(test, feature = "test-support"))]
use super::Played;
use super::osc::ZEROS;
use super::params::VaMode;
use super::stability::JitterScale;
use super::{DUCK_UP, Gain, Lanes, PlainMode, VaEngine, jitter_draw, lbfm, osc};
use crate::dsp::ease::step_of;

impl VaEngine {
    #[inline(never)]
    pub(super) fn render_mix(&mut self, out: &mut [f32; BLOCK_SIZE], l: &Lanes, gain: Gain) {
        self.run(out, l, PlainMode::Mix, gain);
    }

    #[inline(never)]
    pub(super) fn render_sync(&mut self, out: &mut [f32; BLOCK_SIZE], l: &Lanes, gain: Gain) {
        self.run(out, l, PlainMode::Sync, gain);
    }

    /// AM: bank 2's, its product's steps and slope kinks corrected
    /// (`render_am_kinks`, private #660); closed, the uncorrected product.
    #[inline(never)]
    pub(super) fn render_am(&mut self, out: &mut [f32; BLOCK_SIZE], l: &Lanes, gain: Gain) {
        #[cfg(feature = "bank2")]
        if osc::solo::through_whole(|t| t.am(self, out, l, gain)).is_none() {
            self.run(out, l, PlainMode::Am, gain);
        }
        #[cfg(not(feature = "bank2"))]
        self.render_am_kinks(out, l, gain);
    }

    /// AM with its product corrected (private #660, ADR 0321): both oscillators
    /// leave their steps naive and list them (OSC 2 first, so OSC 1's own
    /// marks, its wraps and sub flips, are the block's), and the operator's
    /// corrector (`AmKinks`) steps and bends the product at each, one
    /// sample late. Bank 2's (`*8VaEngine15render_am_kinks*`), reached
    /// through the solos' table (`osc::solo::through_am`).
    #[inline(never)]
    pub fn render_am_kinks(&mut self, out: &mut [f32; BLOCK_SIZE], l: &Lanes, gain: Gain) {
        let Self {
            osc: [o1, o2],
            stab,
            jit,
            osc2: b,
            marks: mk,
            ..
        } = self;
        let js = JitterScale::new(l.d);
        osc::door::osc2_steps(
            o2,
            b,
            mk,
            &l.osc[1],
            &mut jit[1],
            stab,
            js,
            &ZEROS,
            (0.0, 0.0),
        );
        osc::am::osc1_steps(o1, out, mk, &l.osc[0], &mut jit[0], stab, js);
        #[cfg(any(test, feature = "test-support"))]
        {
            self.played = [Some(Played::Pair); 2];
        }
        match gain {
            Some(g) => self.operator_in::<true, true>(out, l, VaMode::Am, g),
            None => self.operator_in::<false, true>(out, l, VaMode::Am, &DUCK_UP[1]),
        }
    }

    #[inline(never)]
    pub(super) fn render_soft_sync(&mut self, out: &mut [f32; BLOCK_SIZE], l: &Lanes, gain: Gain) {
        let Self {
            osc: [o1, o2],
            stab,
            jit,
            osc2: b,
            marks: mk,
            ..
        } = self;
        let js = JitterScale::new(l.d);
        // OSC 1 the shared instance, its wraps marked: OSC 2's turns
        o1.render::<BLOCK_SIZE, true, false, true, false>(
            out,
            mk,
            &l.osc[0],
            &mut jit[0],
            &mut jitter_draw(stab, JitterScale::new(l.d)),
            &ZEROS,
            (0.0, 0.0),
        );
        // OSC 2's reversing render is bank 2's with `bank2` (ADR 0163).
        // Closed, the voice is silent and OSC 2 waits as it was.
        let mut osc2 = |f: &osc::door::ModEntry| {
            f.render(
                o2,
                b,
                mk,
                &l.osc[1],
                &mut jit[1],
                stab,
                js,
                &ZEROS,
                (0.0, 0.0),
            )
        };
        #[cfg(feature = "bank2")]
        if crate::bank2::DOOR_CELL
            .with(|d| osc2(&d.va.osc2_rev))
            .is_none()
        {
            out.fill(0.0);
            return;
        }
        #[cfg(not(feature = "bank2"))]
        osc2(&osc::door::OSC2_REV);
        match gain {
            Some(g) => self.operator::<true>(out, l, VaMode::SoftSync, g),
            None => self.operator::<false>(out, l, VaMode::SoftSync, &DUCK_UP[1]),
        }
    }

    #[inline(never)]
    pub(super) fn render_ring(&mut self, out: &mut [f32; BLOCK_SIZE], l: &Lanes, gain: Gain) {
        self.run(out, l, PlainMode::Ring, gain);
    }

    #[inline(never)]
    pub(super) fn render_xor(&mut self, out: &mut [f32; BLOCK_SIZE], l: &Lanes, gain: Gain) {
        self.run(out, l, PlainMode::Xor, gain);
    }

    #[inline(never)]
    pub(super) fn render_bits(&mut self, out: &mut [f32; BLOCK_SIZE], l: &Lanes, gain: Gain) {
        self.run(out, l, PlainMode::Bits, gain);
    }

    /// MAX: bank 2's, corrected at its oscillators' steps
    /// (`render_max_steps`); closed, its kinks' corrector alone.
    #[inline(never)]
    pub(super) fn render_max(&mut self, out: &mut [f32; BLOCK_SIZE], l: &Lanes, gain: Gain) {
        #[cfg(feature = "bank2")]
        if osc::solo::through_whole(|t| t.max(self, out, l, gain)).is_none() {
            self.max.stepped = 0;
            self.run(out, l, PlainMode::Max, gain);
        }
        #[cfg(not(feature = "bank2"))]
        self.render_max_steps(out, l, gain);
    }

    /// FM (private #601): OSC 2 plain, at unit peak times the index `ix` (from,
    /// to), drives OSC 1's read rate `inc·(1 + I·b)` through zero; the
    /// operator plays OSC 1 alone, with the sub and the chain gain.
    #[inline(never)]
    pub(super) fn render_fm(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        l: &Lanes,
        gain: Gain,
        ix: (f32, f32),
    ) {
        let Self {
            osc: [o1, o2],
            stab,
            jit,
            osc2: b,
            marks: mk,
            ..
        } = self;
        let js = JitterScale::new(l.d);
        o2.render::<BLOCK_SIZE, false, false, false, false>(
            b,
            mk,
            &l.osc[1],
            &mut jit[1],
            &mut jitter_draw(stab, JitterScale::new(l.d)),
            &ZEROS,
            (0.0, 0.0),
        );
        let s = 1.0 / l.pk.b;
        let (mut x, dx) = (ix.0 * s, step_of(ix, BLOCK_SIZE) * s);
        for v in b.iter_mut() {
            x += dx;
            *v *= x;
        }
        // OSC 1's MOD render is bank 2's with `bank2` (ADR 0163). Closed,
        // the voice is silent and OSC 1 waits as it was.
        let mut osc1 = |f: &osc::door::ModEntry| {
            f.render(o1, out, mk, &l.osc[0], &mut jit[0], stab, js, b, (1.0, 0.0))
        };
        #[cfg(feature = "bank2")]
        if crate::bank2::DOOR_CELL
            .with(|d| osc1(&d.va.osc1_mod))
            .is_none()
        {
            out.fill(0.0);
            return;
        }
        #[cfg(not(feature = "bank2"))]
        osc1(&osc::door::OSC1_MOD);
        #[cfg(any(test, feature = "test-support"))]
        {
            self.backwards = self.osc2.iter().any(|&v| v < -1.0);
        }
        match gain {
            Some(g) => self.operator::<true>(out, l, VaMode::Fm, g),
            None => self.operator::<false>(out, l, VaMode::Fm, &DUCK_UP[1]),
        }
    }

    /// LOOPFM (private #613) at BLEND `x` and each oscillator's WAVE `wave`: each
    /// loops back on its own frequency (`lbfm::render_loop` on its
    /// `VarOsc` phase) with its own `b0`, ramped; the operator mixes OSC 2
    /// in to an equal share.
    #[inline(never)]
    pub(super) fn render_loopfm(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        l: &Lanes,
        gain: Gain,
        x: f32,
        wave: [f32; 2],
    ) {
        // each |b0| capped at its block's faster end, as FM's index
        let b0 = [0, 1].map(|k| {
            let (i0, di) = l.osc[k].inc;
            let cap = lbfm::b0_cap(i0.max(i0 + di * BLOCK_SIZE as f32));
            let b = lbfm::target_b0(x, wave[k]);
            let (from, to) = self.lb[k].step(b.max(-cap));
            let from = from.max(-cap);
            (from, step_of((from, to), BLOCK_SIZE))
        });
        let Self {
            osc: [o1, o2],
            stab,
            jit,
            osc2: b,
            marks: mk,
            ..
        } = self;
        let js = JitterScale::new(l.d);
        let mut draw = || js.draw(stab);
        let mut p = o1.phase();
        lbfm::render_loop::<BLOCK_SIZE, true>(
            &mut p,
            b0[0],
            l.osc[0].inc,
            out,
            mk,
            &mut jit[0],
            &mut draw,
        );
        o1.set_phase(p);
        let mut p = o2.phase();
        lbfm::render_loop::<BLOCK_SIZE, false>(
            &mut p,
            b0[1],
            l.osc[1].inc,
            b,
            mk,
            &mut jit[1],
            &mut draw,
        );
        o2.set_phase(p);
        match gain {
            Some(g) => self.operator::<true>(out, l, VaMode::LoopFm, g),
            None => self.operator::<false>(out, l, VaMode::LoopFm, &DUCK_UP[1]),
        }
    }

    /// PHASE (private #602): OSC 2 plain, at unit peak times the depth `dp` (from,
    /// to) cycles, offsets OSC 1's read phase; the read's rate is the
    /// offset's difference (`k = (0, 1)`), but for OSC 2's steps, each a
    /// jump OSC 1 takes at its mark (ADR 0160). The operator plays OSC 1
    /// alone.
    #[inline(never)]
    pub(super) fn render_phase(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        l: &Lanes,
        gain: Gain,
        dp: (f32, f32),
    ) {
        let Self {
            osc: [o1, o2],
            stab,
            jit,
            osc2: b,
            marks: mk,
            pm_prev,
            pm_step,
            ..
        } = self;
        let js = JitterScale::new(l.d);
        let s = 1.0 / l.pk.b;
        let (x0, dx) = (dp.0 * s, step_of(dp, BLOCK_SIZE) * s);
        // both oscillators are bank 2's with `bank2` (ADR 0163)
        let mut play = |osc2: &osc::door::ModEntry, osc1: &osc::door::ModEntry| {
            // OSC 2 naive at its steps, each marked for OSC 1's next sample
            osc2.render(
                o2,
                b,
                mk,
                &l.osc[1],
                &mut jit[1],
                stab,
                js,
                &ZEROS,
                (0.0, 0.0),
            );
            // the last sample's steps are the next block's first
            (mk[0], *pm_step) = (*pm_step, mk[0]);
            let (mut x, mut prev) = (x0, *pm_prev);
            if prev.is_nan() {
                prev = (x0 + dx) * b[0];
            }
            for v in b.iter_mut() {
                x += dx;
                let off = x * *v;
                *v = off - prev;
                prev = off;
            }
            *pm_prev = prev;
            // the read's rate is the rest: each marked sample's difference
            // less its jump (slot 0 is the last block's carry)
            if mk[0][0] < osc::JUMP {
                b[0] -= (x0 + dx) * mk[0][1];
            }
            for &k in o2.pm_marks() {
                let k = usize::from(k);
                if (1..BLOCK_SIZE).contains(&k) {
                    b[k] -= (x0 + dx * (k + 1) as f32) * mk[k][1];
                }
            }
            o1.set_pm_scale((x0, dx));
            osc1.render(o1, out, mk, &l.osc[0], &mut jit[0], stab, js, b, (0.0, 1.0));
        };
        // closed, the voice is silent and both oscillators wait as they were
        #[cfg(feature = "bank2")]
        if crate::bank2::DOOR_CELL
            .with(|d| play(&d.va.osc2_steps, &d.va.osc1_phase))
            .is_none()
        {
            out.fill(0.0);
            return;
        }
        #[cfg(not(feature = "bank2"))]
        play(&osc::door::OSC2_STEPS, &osc::door::OSC1_PHASE);
        match gain {
            Some(g) => self.operator::<true>(out, l, VaMode::Phase, g),
            None => self.operator::<false>(out, l, VaMode::Phase, &DUCK_UP[1]),
        }
    }
}
