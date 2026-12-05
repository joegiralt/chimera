// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE's resonator (BD, TOM, RIM; ADR 0381): a damped two-pole
//! resonator, as the TR-808's bridged-T network rings when pulsed (Werner,
//! Abel & Smith, DAFx-14), computed as a coupled-form "magic circle"
//! (Gordon & Smith, ICMC 1985); its pitch swept from above, linear in
//! frequency; a noise click through a one-pole; a cubic soft clip. A port
//! of the drum-lines prototype's `NimbleKick` the owner heard (2026-12-04).

use super::Strike;
use super::parts::{FLOOR, Live, Ramp, Ring, low_pass, noise, ramped, rot, seeded, soft, t60, tau};
use super::specs::ResonParams;
use crate::dsp::drum::kernel::Blk;
use crate::dsp::drum::types::HitSeed;

ramped! {
    /// Its live coefficients.
    struct Coefs {
        /// The rotation at PITCH.
        e0,
        /// SWEEP's rotation above it, at the sweep's start.
        de,
        /// DECAY's fall a sample.
        decay,
        /// SWEEP TIME's fall a sample.
        kp,
        click,
        /// CLICK DECAY's fall a sample.
        kc,
        /// CLICK TONE's one-pole.
        lp_a,
        /// SOFT's input gain, 1..4.
        drive,
    }
}

impl Coefs {
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.reson.of"))]
    fn of(params: &ResonParams, strike: &Strike) -> Coefs {
        let sr = strike.sr;
        let f0 = params.pitch.get();
        let top = f0 * libm::exp2f(params.sweep.get() / 12.0);
        let e0 = rot(f0, sr);
        Coefs {
            e0,
            de: rot(top, sr) - e0,
            decay: t60(params.decay, sr),
            kp: tau(params.sweep_time, sr),
            click: params.click.get(),
            kc: t60(params.click_decay, sr),
            lp_a: low_pass(params.click_tone.get(), sr),
            drive: 1.0 + 3.0 * params.drive.get(),
        }
    }
}

/// The prototype's output level at velocity 127.
const GAIN: f32 = 0.85;

pub(in crate::dsp::drum) struct Resonator {
    live: Live<Coefs>,
    ring: Ring,
    /// The sweep's fall, 1 to 0.
    sweep: f32,
    /// The click's fall, 1 to 0.
    click: f32,
    /// The click's one-pole.
    lp: f32,
    seed: u32,
    gain: f32,
}

impl Resonator {
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.reson.new"))]
    pub(super) fn new(params: &ResonParams, strike: &Strike, seed: HitSeed) -> Resonator {
        let coefs = Coefs::of(params, strike);
        Resonator {
            live: Live {
                now: coefs,
                step: Coefs::ZERO,
                to: coefs,
                ramp: Ramp::Still,
            },
            ring: Ring::STRUCK,
            sweep: 1.0,
            click: 1.0,
            lp: 0.0,
            seed: seeded(seed.get()),
            gain: GAIN * strike.level.get(),
        }
    }

    /// Its coefficients ramp to `params`'s over the next block.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.reson.retarget")
    )]
    pub(super) fn retarget(&mut self, params: &ResonParams, strike: &Strike) {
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
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.reson.land"))]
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
        unsafe(link_section = ".bank2_nimble.reson.render")
    )]
    pub(super) fn render(&mut self, out: &mut Blk) {
        let Live {
            now: coefs, step, ..
        } = &mut self.live;
        for sample in out.iter_mut() {
            let rotation = coefs.e0 + coefs.de * self.sweep;
            self.sweep *= coefs.kp;
            let body = self.ring.tick(rotation, coefs.decay);
            self.lp += coefs.lp_a * (noise(&mut self.seed) - self.lp);
            let x = body + self.lp * coefs.click * self.click;
            self.click *= coefs.kc;
            *sample = self.gain * soft(coefs.drive * x);
            coefs.advance(step);
        }
    }

    /// Rung out: the ring and the click under −80 dB.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.reson.spent"))]
    pub(super) fn spent(&self) -> bool {
        self.ring.spent() && self.live.now.click * self.click < FLOOR
    }
}
