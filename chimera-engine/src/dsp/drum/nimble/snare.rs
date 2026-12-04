// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE SD (ADR 0381): two damped resonators, the heads at 1 : 1.83,
//! their pitch bent down over 8 ms, beside noise through a one-pole
//! low-pass and high-pass under its own envelope: the TR-808 snare's
//! structure (Werner, Abel & Smith, DAFx-14, for the resonator; Gordon
//! Reid, "Synth Secrets: Practical Snare Drum Synthesis", Sound On Sound,
//! 2002). A port of the drum-lines prototype's `NimbleSnare` the owner
//! heard (2026-12-04).

use super::Strike;
use super::parts::{
    FLOOR, HighPass, Live, Ramp, Ring, high_pass, low_pass, noise, ramped, rot, seeded, soft, t60,
    tau,
};
use super::specs::SnareParams;
use crate::dsp::drum::kernel::Blk;
use crate::dsp::drum::types::{HitSeed, Seconds};

/// The upper head over the lower.
const UPPER: f32 = 1.83;

/// The bend's fall to 1/e.
const BEND_TIME: Seconds = Seconds::new(0.008);

/// The upper head's DECAY, a share of the lower's.
const UPPER_DECAY: f32 = 0.6;

/// The prototype's output level at velocity 127.
const GAIN: f32 = 0.95;

/// The heads' share in the clip's input.
const BODY: f32 = 0.8;

ramped! {
    /// Its live coefficients.
    struct Coefs {
        e_lo,
        e_hi,
        /// BEND's rotation above the lower head at its start.
        de,
        r_lo,
        r_hi,
        snappy,
        /// SNAP DECAY's fall a sample.
        ks,
        /// TONE's high-pass.
        hp_a,
        /// LOW PASS's one-pole.
        lp_a,
        balance,
    }
}

impl Coefs {
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.snare.of.58"))]
    fn of(p: &SnareParams, s: &Strike) -> Coefs {
        let sr = s.sr;
        let f0 = p.pitch.get();
        let (e_lo, e_hi) = (rot(f0, sr), rot(UPPER * f0, sr));
        // The upper head bends `UPPER` times as far: held under the top
        // rotation, where the magic circle stays stable.
        let top = rot(f32::MAX, sr);
        let de = (rot(f0 * libm::exp2f(p.bend.get() / 12.0), sr) - e_lo)
            .min((top - e_hi) / UPPER)
            .max(0.0);
        Coefs {
            e_lo,
            e_hi,
            de,
            r_lo: t60(p.decay, sr),
            r_hi: t60(Seconds::new(UPPER_DECAY * p.decay.get()), sr),
            snappy: p.snappy.get(),
            ks: t60(p.snap_decay, sr),
            hp_a: high_pass(p.tone.get(), sr),
            lp_a: low_pass(p.low_pass.get(), sr),
            balance: p.balance.get(),
        }
    }
}

pub(in crate::dsp::drum) struct Snare {
    live: Live<Coefs>,
    lo: Ring,
    hi: Ring,
    /// The bend's fall, 1 to 0, and its factor a sample.
    bend: f32,
    kb: f32,
    /// The wires' fall, 1 to 0.
    snap: f32,
    lp: f32,
    hp: HighPass,
    seed: u32,
    gain: f32,
}

impl Snare {
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.snare.new.95")
    )]
    pub(super) fn new(p: &SnareParams, s: &Strike, seed: HitSeed) -> Snare {
        let c = Coefs::of(p, s);
        Snare {
            live: Live {
                now: c,
                step: Coefs::ZERO,
                to: c,
                ramp: Ramp::Still,
            },
            lo: Ring::STRUCK,
            hi: Ring::STRUCK,
            bend: 1.0,
            kb: tau(BEND_TIME, s.sr),
            snap: 1.0,
            lp: 0.0,
            hp: HighPass::default(),
            seed: seeded(seed.get()),
            gain: GAIN * s.level.get(),
        }
    }

    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.snare.retarget.118")
    )]
    pub(super) fn retarget(&mut self, p: &SnareParams, s: &Strike) {
        let l = &mut self.live;
        l.to = Coefs::of(p, s);
        l.step = l.now.step_to(&l.to);
        l.ramp = Ramp::Moving;
    }

    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.snare.land.125")
    )]
    /// Its coefficients now and where they ramp: the tests'.
    #[cfg(test)]
    pub(super) fn ramp(&self) -> (&Coefs, &Coefs) {
        (&self.live.now, &self.live.to)
    }

    pub(super) fn land(&mut self) {
        let l = &mut self.live;
        if l.ramp == Ramp::Moving {
            l.now = l.to;
            l.step = Coefs::ZERO;
            l.ramp = Ramp::Still;
        }
    }

    #[inline(never)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.snare.render.135")
    )]
    pub(super) fn render(&mut self, out: &mut Blk) {
        let Live {
            now: c, step: d, ..
        } = &mut self.live;
        for o in out.iter_mut() {
            let bend = c.de * self.bend;
            self.bend *= self.kb;
            let lo = self.lo.tick(c.e_lo + bend, c.r_lo);
            let hi = self.hi.tick(c.e_hi + UPPER * bend, c.r_hi);
            self.lp += c.lp_a * (noise(&mut self.seed) - self.lp);
            let wires = self.hp.tick(self.lp, c.hp_a) * c.snappy * self.snap;
            self.snap *= c.ks;
            let body = lo + c.balance * (hi - lo);
            *o = self.gain * soft(BODY * body + wires);
            c.advance(d);
        }
    }

    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.snare.spent.153")
    )]
    pub(super) fn spent(&self) -> bool {
        self.lo.spent() && self.hi.spent() && self.live.now.snappy * self.snap < FLOOR
    }
}
