// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE COWBELL (ADR 0386): inspired by the classic analog-drum-machine
//! cowbell, two square oscillators at its documented 540 and 800 Hz
//! (Roland TR-808 service notes; Werner, Abel & Smith, "More Cowbell: a
//! physically-informed, circuit-bendable, digital model of the TR-808
//! cowbell", AES 137th Convention, 2014; Reid, "Synthesizing Cowbells and
//! Claves", Synth Secrets, Sound On Sound), summed, into one
//! zero-delay-feedback band-pass (Zavalishin 2012; Simper 2013) under the
//! well-known two-stage envelope: a short loud strike falling fast, then
//! a longer quieter tail. HAT's squares and band-pass, two squares in
//! place of six, no noise and no high-pass (the band-pass takes the DC).
//! Its squares are naive, so they alias, as HAT's do.

use super::Strike;
use super::parts::{FLOOR, Live, Ramp, Squares, Svf, SvfCoefs, ramped, t60, turn_bits};
use super::specs::CowbellParams;
use crate::dsp::drum::kernel::Blk;

/// The upper square over the lower: 800 over 540 Hz.
const INTERVAL: f32 = 800.0 / 540.0;

/// Their phases at the strike, a whole turn 2^32: apart, so the first
/// edges don't land together.
const PHASES: [u32; 2] = [0, 0x5000_0000];

ramped! {
    /// Its live coefficients but the squares' increments.
    struct Coefs {
        a1,
        a2,
        a3,
        /// The strike's fall a sample.
        k_strike,
        /// The tail's fall a sample.
        k_tail,
        /// The tail's level, the strike's the rest.
        tail,
    }
}

impl Coefs {
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.cowbell.of"))]
    fn of(params: &CowbellParams, strike: &Strike) -> Coefs {
        let band = SvfCoefs::band(params.tone.get(), params.res.get(), strike.sr);
        Coefs {
            a1: band.a1,
            a2: band.a2,
            a3: band.a3,
            k_strike: t60(params.strike, strike.sr),
            k_tail: t60(params.decay, strike.sr),
            tail: params.tail.get(),
        }
    }
}

/// The squares' increments a sample at PITCH and SPREAD, each under 0.45
/// of the rate.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_nimble.cowbell.incs")
)]
fn incs(params: &CowbellParams, strike: &Strike) -> [u32; 2] {
    let f0 = params.pitch.get() / strike.sr.hz();
    let upper = 1.0 + (INTERVAL - 1.0) * params.spread.get();
    [1.0, upper].map(|ratio| turn_bits(crate::dsp::clampf(f0 * ratio, 0.0, 0.45)))
}

pub(in crate::dsp::drum) struct Cowbell {
    live: Live<Coefs>,
    squares: Squares<2>,
    band: Svf,
    /// The two stages, each 1 falling.
    strike_env: f32,
    tail_env: f32,
    /// The hit's level: at velocity 127 its defaults peak near −3 dBFS, as
    /// NIMBLE BD's, SD's and CLAP's do, with no gain of its own.
    gain: f32,
}

impl Cowbell {
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.cowbell.new"))]
    pub(super) fn new(params: &CowbellParams, strike: &Strike) -> Cowbell {
        let coefs = Coefs::of(params, strike);
        Cowbell {
            live: Live {
                now: coefs,
                step: Coefs::ZERO,
                to: coefs,
                ramp: Ramp::Still,
            },
            squares: Squares::new(PHASES, incs(params, strike)),
            band: Svf::default(),
            strike_env: 1.0,
            tail_env: 1.0,
            gain: strike.level.get(),
        }
    }

    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.cowbell.retarget")
    )]
    pub(super) fn retarget(&mut self, params: &CowbellParams, strike: &Strike) {
        let live = &mut self.live;
        live.to = Coefs::of(params, strike);
        live.step = live.now.step_to(&live.to);
        live.ramp = Ramp::Moving;
        self.squares.retarget(incs(params, strike));
    }

    /// Its coefficients now, their step a sample and their target, the
    /// squares' increments among them: the tests'.
    #[cfg(test)]
    pub(super) fn ramp(&self) -> [super::std::vec::Vec<f32>; 3] {
        let live = &self.live;
        let mut out = [&live.now, &live.step, &live.to]
            .map(|coefs| coefs.values().collect::<super::std::vec::Vec<f32>>());
        for (row, turns) in out.iter_mut().zip(self.squares.turns()) {
            row.extend(turns);
        }
        out
    }

    /// A ramp done: on its target exactly.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.cowbell.land")
    )]
    pub(super) fn land(&mut self) {
        let live = &mut self.live;
        if live.ramp == Ramp::Moving {
            live.now = live.to;
            live.step = Coefs::ZERO;
            live.ramp = Ramp::Still;
            self.squares.land();
        }
    }

    #[inline(never)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.cowbell.render")
    )]
    pub(super) fn render(&mut self, out: &mut Blk) {
        let Live {
            now: coefs, step, ..
        } = &mut self.live;
        for sample in out.iter_mut() {
            // The squares high, summed: −1, 0 or 1 about the middle.
            // ponytail: the fallback can't run (two squares count to 2); kept
            // because a typed u8 count cost HAT 5 cycles a sample.
            let high = f32::from(u8::try_from(self.squares.tick()).unwrap_or(1));
            let band = self.band.band(high - 1.0, coefs.a1, coefs.a2, coefs.a3);
            let env = self.strike_env + coefs.tail * (self.tail_env - self.strike_env);
            *sample = self.gain * env * band;
            self.strike_env *= coefs.k_strike;
            self.tail_env *= coefs.k_tail;
            coefs.advance(step);
        }
    }

    /// Both stages under −80 dB as mixed.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.cowbell.spent")
    )]
    pub(super) fn spent(&self) -> bool {
        let tail = self.live.now.tail;
        self.strike_env + tail * (self.tail_env - self.strike_env) < FLOOR
    }
}
