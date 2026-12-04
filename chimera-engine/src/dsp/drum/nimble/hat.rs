// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE HAT (ADR 0381): six square oscillators at the TR-808's
//! documented frequency ratios (Roland TR-808 service notes; Werner &
//! Abel, "The TR-808 cymbal: a physically-informed, circuit-bendable,
//! digital model", ICMC 2014), summed as their top bits, with noise, into
//! one zero-delay-feedback band-pass (Zavalishin 2012; Simper 2013) and a
//! one-pole high-pass, under its envelope. Closed and open are DECAY, as
//! METAL HAT's. A port of the drum-lines prototype's `NimbleHat` the owner
//! heard (2026-12-04): its squares are naive, so they alias, as heard.

use super::Strike;
use super::parts::{
    FLOOR, HighPass, Live, Ramp, Svf, SvfCoefs, high_pass, noise, ramped, seeded, t60,
};
use super::specs::HatParams;
use crate::dsp::drum::kernel::Blk;
use crate::dsp::drum::types::HitSeed;

/// The six squares over the lowest: the TR-808's 205.3, 304.4, 369.6,
/// 522.7, 540 and 800 Hz over 205.3.
const SQUARES: [f32; 6] = [1.0, 1.4827, 1.8003, 2.5460, 2.6303, 3.8968];

/// Their phases at the strike, a whole turn 2^32: spread, as the
/// prototype's.
const PHASES: [u32; 6] = [
    0,
    0x3000_0000,
    0x7000_0000,
    0x1000_0000,
    0x9000_0000,
    0x5000_0000,
];

/// The prototype's output level at velocity 127.
const GAIN: f32 = 1.5;

/// A whole turn.
const TURN: f32 = 4_294_967_296.0;

ramped! {
    /// Its live coefficients but the squares' increments.
    struct Coefs {
        a1,
        a2,
        a3,
        /// HIGH PASS's.
        hp_a,
        /// DECAY's fall a sample.
        ke,
        noise,
    }
}

impl Coefs {
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.hat.of.58"))]
    fn of(p: &HatParams, s: &Strike) -> Coefs {
        let b = SvfCoefs::band(p.tone.get(), p.res.get(), s.sr);
        Coefs {
            a1: b.a1,
            a2: b.a2,
            a3: b.a3,
            hp_a: high_pass(p.high_pass.get(), s.sr),
            ke: t60(p.decay, s.sr),
            noise: p.noise.get(),
        }
    }
}

/// The squares' increments a sample at PITCH and SPREAD, each under 0.45
/// of the rate.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.hat.incs.75"))]
fn incs(p: &HatParams, s: &Strike) -> [u32; 6] {
    let top = 0.45 * s.sr.hz();
    let f0 = p.pitch.get();
    let spread = p.spread.get();
    SQUARES.map(|r| {
        let hz = (f0 * (1.0 + (r - 1.0) * spread)).clamp(0.0, top);
        (hz / s.sr.hz() * TURN) as u32
    })
}

pub(in crate::dsp::drum) struct Hat {
    live: Live<Coefs>,
    inc: [u32; 6],
    /// Each increment's step a sample, and its target.
    inc_step: [i32; 6],
    inc_to: [u32; 6],
    ph: [u32; 6],
    band: Svf,
    hp: HighPass,
    /// The envelope, 1 falling.
    env: f32,
    seed: u32,
    gain: f32,
}

impl Hat {
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.hat.new.103"))]
    pub(super) fn new(p: &HatParams, s: &Strike, seed: HitSeed) -> Hat {
        let c = Coefs::of(p, s);
        let inc = incs(p, s);
        Hat {
            live: Live {
                now: c,
                step: Coefs::ZERO,
                to: c,
                ramp: Ramp::Still,
            },
            inc,
            inc_step: [0; 6],
            inc_to: inc,
            ph: PHASES,
            band: Svf::default(),
            hp: HighPass::default(),
            env: 1.0,
            seed: seeded(seed.get()),
            gain: GAIN * s.level.get(),
        }
    }

    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.hat.retarget.127")
    )]
    pub(super) fn retarget(&mut self, p: &HatParams, s: &Strike) {
        let l = &mut self.live;
        l.to = Coefs::of(p, s);
        l.step = l.now.step_to(&l.to);
        l.ramp = Ramp::Moving;
        self.inc_to = incs(p, s);
        for ((step, &to), &now) in self.inc_step.iter_mut().zip(&self.inc_to).zip(&self.inc) {
            // Both under 2^31: the difference fits.
            *step = (to as i32 - now as i32) / crate::hw::BLOCK_SIZE as i32;
        }
    }

    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.hat.land.139")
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
            self.inc = self.inc_to;
            self.inc_step = [0; 6];
        }
    }

    #[inline(never)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.hat.render.151")
    )]
    pub(super) fn render(&mut self, out: &mut Blk) {
        let Live {
            now: c, step: d, ..
        } = &mut self.live;
        for o in out.iter_mut() {
            let mut sum: i32 = 0;
            for ((ph, inc), step) in self.ph.iter_mut().zip(&mut self.inc).zip(&self.inc_step) {
                *ph = ph.wrapping_add(*inc);
                *inc = inc.wrapping_add(*step as u32);
                sum += (*ph >> 31) as i32;
            }
            let x = (sum as f32 - 3.0) * (1.0 / 3.0) + c.noise * noise(&mut self.seed);
            let band = self.band.band(x, c.a1, c.a2, c.a3);
            *o = self.gain * self.env * self.hp.tick(band, c.hp_a);
            self.env *= c.ke;
            c.advance(d);
        }
    }

    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.hat.spent.170")
    )]
    pub(super) fn spent(&self) -> bool {
        self.env < FLOOR
    }
}
