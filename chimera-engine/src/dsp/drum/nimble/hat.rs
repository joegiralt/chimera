// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE HAT (ADR 0381): six square oscillators at the TR-808's
//! documented frequency ratios (Roland TR-808 service notes; Werner, Abel
//! & Smith, "The TR-808 cymbal: a physically-informed, circuit-bendable,
//! digital model", ICMC–SMC 2014), summed as their top bits, with noise, into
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

/// `turns` (0..1) as a phase increment, a whole turn 2^32: `1 + turns`'s
/// 23 mantissa bits, the top of the turn's 32 (a resolution of 2^-23 of a
/// turn, 6 mHz at 48 kHz).
pub(super) fn turn_bits(turns: f32) -> u32 {
    ((1.0 + turns).to_bits() & 0x007F_FFFF) << 9_u32
}

/// `to` less `from` over a block, the step a sample of a ramp between two
/// increments (wrapping, as their difference is under half a turn).
pub(super) fn step_bits(from: u32, to: u32) -> u32 {
    let signed = i32::from_ne_bytes(to.wrapping_sub(from).to_ne_bytes());
    u32::from_ne_bytes((signed / 64_i32).to_ne_bytes())
}

/// The prototype's output level at velocity 127.
const GAIN: f32 = 1.5;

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
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.hat.of"))]
    fn of(params: &HatParams, strike: &Strike) -> Coefs {
        let band = SvfCoefs::band(params.tone.get(), params.res.get(), strike.sr);
        Coefs {
            a1: band.a1,
            a2: band.a2,
            a3: band.a3,
            hp_a: high_pass(params.high_pass.get(), strike.sr),
            ke: t60(params.decay, strike.sr),
            noise: params.noise.get(),
        }
    }
}

/// The squares' increments a sample at PITCH and SPREAD, each under 0.45
/// of the rate.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.hat.incs"))]
fn incs(params: &HatParams, strike: &Strike) -> [u32; 6] {
    let top = 0.45_f32;
    let f0 = params.pitch.get() / strike.sr.hz();
    let spread = params.spread.get();
    SQUARES.map(|ratio| {
        turn_bits(crate::dsp::clampf(
            f0 * (1.0 + (ratio - 1.0) * spread),
            0.0,
            top,
        ))
    })
}

pub(in crate::dsp::drum) struct Hat {
    live: Live<Coefs>,
    /// Each square's increment a sample, a whole turn 2^32, its step a
    /// sample (wrapping), and its target.
    inc: [u32; 6],
    inc_step: [u32; 6],
    inc_to: [u32; 6],
    /// Each square's phase, a whole turn 2^32.
    phase: [u32; 6],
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
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.hat.new"))]
    pub(super) fn new(params: &HatParams, strike: &Strike, seed: HitSeed) -> Hat {
        let coefs = Coefs::of(params, strike);
        let inc = incs(params, strike);
        Hat {
            live: Live {
                now: coefs,
                step: Coefs::ZERO,
                to: coefs,
                ramp: Ramp::Still,
            },
            inc,
            inc_step: [0; 6],
            inc_to: inc,
            phase: PHASES,
            band: Svf::default(),
            hp: HighPass::default(),
            env: 1.0,
            seed: seeded(seed.get()),
            gain: GAIN * strike.level.get(),
        }
    }

    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.hat.retarget")
    )]
    pub(super) fn retarget(&mut self, params: &HatParams, strike: &Strike) {
        let live = &mut self.live;
        live.to = Coefs::of(params, strike);
        live.step = live.now.step_to(&live.to);
        live.ramp = Ramp::Moving;
        self.inc_to = incs(params, strike);
        for ((step, &to), &now) in self.inc_step.iter_mut().zip(&self.inc_to).zip(&self.inc) {
            *step = step_bits(now, to);
        }
    }

    /// Its coefficients now, their step a sample and their target, the
    /// squares' increments among them: the tests'.
    #[cfg(test)]
    pub(super) fn ramp(&self) -> [super::std::vec::Vec<f32>; 3] {
        // The squares' increments too, in turns (a step's sign kept).
        let turns = |inc: &u32| (f64::from(*inc) / 4_294_967_296.0) as f32;
        let signed = |step: &u32| {
            (f64::from(i32::from_ne_bytes(step.to_ne_bytes())) / 4_294_967_296.0) as f32
        };
        let live = &self.live;
        let mut out = [&live.now, &live.step, &live.to]
            .map(|coefs| coefs.values().collect::<super::std::vec::Vec<f32>>());
        out[0].extend(self.inc.iter().map(turns));
        out[1].extend(self.inc_step.iter().map(signed));
        out[2].extend(self.inc_to.iter().map(turns));
        out
    }

    /// A ramp done: on its target exactly.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.hat.land"))]
    pub(super) fn land(&mut self) {
        let live = &mut self.live;
        if live.ramp == Ramp::Moving {
            live.now = live.to;
            live.step = Coefs::ZERO;
            live.ramp = Ramp::Still;
            self.inc = self.inc_to;
            self.inc_step = [0; 6];
        }
    }

    #[inline(never)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.hat.render"))]
    pub(super) fn render(&mut self, out: &mut Blk) {
        let Live {
            now: coefs, step, ..
        } = &mut self.live;
        for sample in out.iter_mut() {
            let mut high = 0_u32;
            let squares = self.phase.iter_mut().zip(&mut self.inc).zip(&self.inc_step);
            for ((phase, inc), step) in squares {
                *phase = phase.wrapping_add(*inc);
                *inc = inc.wrapping_add(*step);
                high += *phase >> 31_u32;
            }
            let count = f32::from(u8::try_from(high).unwrap_or(3));
            let x = (count - 3.0) * (1.0 / 3.0) + coefs.noise * noise(&mut self.seed);
            let band = self.band.band(x, coefs.a1, coefs.a2, coefs.a3);
            *sample = self.gain * self.env * self.hp.tick(band, coefs.hp_a);
            self.env *= coefs.ke;
            coefs.advance(step);
        }
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.hat.spent"))]
    pub(super) fn spent(&self) -> bool {
        self.env < FLOOR
    }
}
