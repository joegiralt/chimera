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
        r,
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
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.reson.of.40"))]
    fn of(p: &ResonParams, s: &Strike) -> Coefs {
        let sr = s.sr;
        let f0 = p.pitch.get();
        let top = f0 * libm::exp2f(p.sweep.get() / 12.0);
        let e0 = rot(f0, sr);
        Coefs {
            e0,
            de: rot(top, sr) - e0,
            r: t60(p.decay, sr),
            kp: tau(p.sweep_time, sr),
            click: p.click.get(),
            kc: t60(p.click_decay, sr),
            lp_a: low_pass(p.click_tone.get(), sr),
            drive: 1.0 + 3.0 * p.drive.get(),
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
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.reson.new.77")
    )]
    pub(super) fn new(p: &ResonParams, s: &Strike, seed: HitSeed) -> Resonator {
        let c = Coefs::of(p, s);
        Resonator {
            live: Live {
                now: c,
                step: Coefs::ZERO,
                to: c,
                ramp: Ramp::Still,
            },
            ring: Ring::STRUCK,
            sweep: 1.0,
            click: 1.0,
            lp: 0.0,
            seed: seeded(seed.get()),
            gain: GAIN * s.level.get(),
        }
    }

    /// Its coefficients ramp to `p`'s over the next block.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.reson.retarget.98")
    )]
    pub(super) fn retarget(&mut self, p: &ResonParams, s: &Strike) {
        let l = &mut self.live;
        l.to = Coefs::of(p, s);
        l.step = l.now.step_to(&l.to);
        l.ramp = Ramp::Moving;
    }

    /// A ramp done: on its target exactly.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.reson.land.106")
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
        unsafe(link_section = ".bank2_nimble.reson.render.116")
    )]
    pub(super) fn render(&mut self, out: &mut Blk) {
        let Live {
            now: c, step: d, ..
        } = &mut self.live;
        for o in out.iter_mut() {
            let e = c.e0 + c.de * self.sweep;
            self.sweep *= c.kp;
            let body = self.ring.tick(e, c.r);
            self.lp += c.lp_a * (noise(&mut self.seed) - self.lp);
            let x = body + self.lp * c.click * self.click;
            self.click *= c.kc;
            *o = self.gain * soft(c.drive * x);
            c.advance(d);
        }
    }

    /// Rung out: the ring and the click under −80 dB.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.reson.spent.133")
    )]
    pub(super) fn spent(&self) -> bool {
        self.ring.spent() && self.live.now.click * self.click < FLOOR
    }
}
