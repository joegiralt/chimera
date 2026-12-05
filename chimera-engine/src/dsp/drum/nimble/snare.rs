// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE SD (ADR 0381): two damped resonators, the heads at 1 : 1.83,
//! their pitch bent down over 8 ms, beside noise through a one-pole
//! low-pass and high-pass under its own envelope: the TR-808 snare's
//! structure (Roland TR-808 service notes; Werner, Abel & Smith, DAFx-14,
//! for the resonator). A port of the drum-lines prototype's `NimbleSnare`
//! the owner heard (2026-12-04).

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
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.snare.of"))]
    fn of(params: &SnareParams, strike: &Strike) -> Coefs {
        let sr = strike.sr;
        let f0 = params.pitch.get();
        let (e_lo, e_hi) = (rot(f0, sr), rot(UPPER * f0, sr));
        // The upper head bends `UPPER` times as far: held under the top
        // rotation, where the magic circle stays stable.
        let top = rot(f32::MAX, sr);
        let de = (rot(f0 * libm::exp2f(params.bend.get() / 12.0), sr) - e_lo)
            .min((top - e_hi) / UPPER)
            .max(0.0);
        Coefs {
            e_lo,
            e_hi,
            de,
            r_lo: t60(params.decay, sr),
            r_hi: t60(Seconds::new(UPPER_DECAY * params.decay.get()), sr),
            snappy: params.snappy.get(),
            ks: t60(params.snap_decay, sr),
            hp_a: high_pass(params.tone.get(), sr),
            lp_a: low_pass(params.low_pass.get(), sr),
            balance: params.balance.get(),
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
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.snare.new"))]
    pub(super) fn new(params: &SnareParams, strike: &Strike, seed: HitSeed) -> Snare {
        let coefs = Coefs::of(params, strike);
        Snare {
            live: Live {
                now: coefs,
                step: Coefs::ZERO,
                to: coefs,
                ramp: Ramp::Still,
            },
            lo: Ring::STRUCK,
            hi: Ring::STRUCK,
            bend: 1.0,
            kb: tau(BEND_TIME, strike.sr),
            snap: 1.0,
            lp: 0.0,
            hp: HighPass::default(),
            seed: seeded(seed.get()),
            gain: GAIN * strike.level.get(),
        }
    }

    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.snare.retarget")
    )]
    pub(super) fn retarget(&mut self, params: &SnareParams, strike: &Strike) {
        let live = &mut self.live;
        live.to = Coefs::of(params, strike);
        live.step = live.now.step_to(&live.to);
        live.ramp = Ramp::Moving;
    }

    /// Its coefficients now, their step a sample and their target: the
    /// tests'.
    #[cfg(test)]
    pub(super) fn ramp(&self) -> [super::std::vec::Vec<f32>; 3] {
        let live = &self.live;
        [&live.now, &live.step, &live.to].map(|coefs| coefs.values().collect())
    }

    /// A ramp done: on its target exactly.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.snare.land"))]
    pub(super) fn land(&mut self) {
        let live = &mut self.live;
        if live.ramp == Ramp::Moving {
            live.now = live.to;
            live.step = Coefs::ZERO;
            live.ramp = Ramp::Still;
        }
    }

    #[inline(never)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.snare.render")
    )]
    pub(super) fn render(&mut self, out: &mut Blk) {
        let Live {
            now: coefs, step, ..
        } = &mut self.live;
        for sample in out.iter_mut() {
            let bend = coefs.de * self.bend;
            self.bend *= self.kb;
            let lo = self.lo.tick(coefs.e_lo + bend, coefs.r_lo);
            let hi = self.hi.tick(coefs.e_hi + UPPER * bend, coefs.r_hi);
            self.lp += coefs.lp_a * (noise(&mut self.seed) - self.lp);
            let wires = self.hp.tick(self.lp, coefs.hp_a) * coefs.snappy * self.snap;
            self.snap *= coefs.ks;
            let body = lo + coefs.balance * (hi - lo);
            *sample = self.gain * soft(BODY * body + wires);
            coefs.advance(step);
        }
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.snare.spent"))]
    pub(super) fn spent(&self) -> bool {
        self.lo.spent() && self.hi.spent() && self.live.now.snappy * self.snap < FLOOR
    }
}
