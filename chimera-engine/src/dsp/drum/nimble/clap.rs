// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE CLAP (ADR 0381): noise through one zero-delay-feedback
//! band-pass under a burst of claps, each a fast fall, and a longer tail
//! from the last: the TR-808 clap's structure (Gordon Reid, "Synth
//! Secrets: Practical Snare Drum Synthesis / Claps", Sound On Sound,
//! 2002). A port of the drum-lines prototype's `NimbleClap` the owner
//! heard (2026-12-04), its claps counted down rather than by a modulo a
//! sample.

use super::Strike;
use super::parts::{FLOOR, Live, Ramp, Svf, SvfCoefs, noise, ramped, seeded, t60, tau};
use super::specs::ClapParams;
use crate::dsp::drum::kernel::Blk;
use crate::dsp::drum::laws::ClapCount;
use crate::dsp::drum::types::HitSeed;

/// The prototype's output level at velocity 127.
const GAIN: f32 = 1.1;

ramped! {
    /// Its live coefficients.
    struct Coefs {
        a1,
        a2,
        a3,
        /// BURST's fall a sample.
        kb,
        /// DECAY's (the tail's) fall a sample.
        kt,
        tail,
    }
}

impl Coefs {
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.clap.of"))]
    fn of(params: &ClapParams, strike: &Strike) -> Coefs {
        let band = SvfCoefs::band(params.tone.get(), params.res.get(), strike.sr);
        Coefs {
            a1: band.a1,
            a2: band.a2,
            a3: band.a3,
            kb: tau(params.burst, strike.sr),
            kt: t60(params.decay, strike.sr),
            tail: params.tail.get(),
        }
    }
}

/// SPREAD's gap in whole samples, at least one.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.clap.gap"))]
fn gap(params: &ClapParams, strike: &Strike) -> f32 {
    libm::floorf(params.spread.get() * strike.sr.hz()).max(1.0)
}

pub(in crate::dsp::drum) struct Clap {
    live: Live<Coefs>,
    /// Claps in all, and struck so far.
    claps: ClapCount,
    struck: u8,
    /// Whole samples between claps, and to the next.
    gap: f32,
    next_in: f32,
    band: Svf,
    /// The clap's fall and the tail's, 1 falling.
    burst: f32,
    tail: f32,
    seed: u32,
    gain: f32,
}

impl Clap {
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.clap.new"))]
    pub(super) fn new(params: &ClapParams, strike: &Strike, seed: HitSeed) -> Clap {
        let coefs = Coefs::of(params, strike);
        Clap {
            live: Live {
                now: coefs,
                step: Coefs::ZERO,
                to: coefs,
                ramp: Ramp::Still,
            },
            claps: params.claps,
            struck: 0,
            gap: gap(params, strike),
            next_in: 0.0,
            band: Svf::default(),
            burst: 0.0,
            tail: 0.0,
            seed: seeded(seed.get()),
            gain: GAIN * strike.level.get(),
        }
    }

    /// CLAPS and SPREAD move the claps still to come; the rest ramp.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.clap.retarget")
    )]
    pub(super) fn retarget(&mut self, params: &ClapParams, strike: &Strike) {
        let live = &mut self.live;
        live.to = Coefs::of(params, strike);
        live.step = live.now.step_to(&live.to);
        live.ramp = Ramp::Moving;
        self.claps = params.claps;
        self.gap = gap(params, strike);
        self.next_in = self.next_in.min(self.gap);
    }

    /// Its coefficients now and where they ramp: the tests'.
    #[cfg(test)]
    pub(super) fn ramp(&self) -> (&Coefs, &Coefs) {
        (&self.live.now, &self.live.to)
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.clap.land"))]
    pub(super) fn land(&mut self) {
        let live = &mut self.live;
        if live.ramp == Ramp::Moving {
            live.now = live.to;
            live.step = Coefs::ZERO;
            live.ramp = Ramp::Still;
        }
    }

    #[inline(never)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.clap.render"))]
    pub(super) fn render(&mut self, out: &mut Blk) {
        let Live {
            now: coefs, step, ..
        } = &mut self.live;
        let claps = self.claps.get();
        for sample in out.iter_mut() {
            if self.next_in <= 0.0 && self.struck < claps {
                self.burst = 1.0;
                self.struck += 1;
                if self.struck == claps {
                    self.tail = 1.0;
                }
                self.next_in = self.gap;
            }
            self.next_in -= 1.0;
            let band = self
                .band
                .band(noise(&mut self.seed), coefs.a1, coefs.a2, coefs.a3);
            *sample = self.gain * band * (self.burst + coefs.tail * self.tail);
            self.burst *= coefs.kb;
            self.tail *= coefs.kt;
            coefs.advance(step);
        }
    }

    /// Every clap struck, and the last's fall and tail under −80 dB.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.clap.spent"))]
    pub(super) fn spent(&self) -> bool {
        self.struck >= self.claps.get()
            && self.burst < FLOOR
            && self.live.now.tail * self.tail < FLOOR
    }
}
