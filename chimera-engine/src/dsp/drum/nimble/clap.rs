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
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.clap.of.38"))]
    fn of(p: &ClapParams, s: &Strike) -> Coefs {
        let b = SvfCoefs::band(p.tone.get(), p.q.get(), s.sr);
        Coefs {
            a1: b.a1,
            a2: b.a2,
            a3: b.a3,
            kb: tau(p.burst, s.sr),
            kt: t60(p.decay, s.sr),
            tail: p.tail.get(),
        }
    }
}

/// SPREAD's gap in samples, at least one.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.clap.gap.52"))]
fn gap(p: &ClapParams, s: &Strike) -> u32 {
    ((p.spread.get() * s.sr.hz()) as u32).max(1)
}

pub(in crate::dsp::drum) struct Clap {
    live: Live<Coefs>,
    /// Claps in all, and struck so far.
    claps: ClapCount,
    struck: u8,
    /// Samples between claps, and to the next.
    gap: u32,
    next_in: u32,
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
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.clap.new.75"))]
    pub(super) fn new(p: &ClapParams, s: &Strike, seed: HitSeed) -> Clap {
        let c = Coefs::of(p, s);
        Clap {
            live: Live {
                now: c,
                step: Coefs::ZERO,
                to: c,
                ramp: Ramp::Still,
            },
            claps: p.claps,
            struck: 0,
            gap: gap(p, s),
            next_in: 0,
            band: Svf::default(),
            burst: 0.0,
            tail: 0.0,
            seed: seeded(seed.get()),
            gain: GAIN * s.level.get(),
        }
    }

    /// CLAPS and SPREAD move the claps still to come; the rest ramp.
    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.clap.retarget.99")
    )]
    pub(super) fn retarget(&mut self, p: &ClapParams, s: &Strike) {
        let l = &mut self.live;
        l.to = Coefs::of(p, s);
        l.step = l.now.step_to(&l.to);
        l.ramp = Ramp::Moving;
        self.claps = p.claps;
        self.gap = gap(p, s);
        self.next_in = self.next_in.min(self.gap);
    }

    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.clap.land.109")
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
        unsafe(link_section = ".bank2_nimble.clap.render.119")
    )]
    pub(super) fn render(&mut self, out: &mut Blk) {
        let Live {
            now: c, step: d, ..
        } = &mut self.live;
        let claps = self.claps.get();
        for o in out.iter_mut() {
            if self.next_in == 0 && self.struck < claps {
                self.burst = 1.0;
                self.struck += 1;
                if self.struck == claps {
                    self.tail = 1.0;
                }
                self.next_in = self.gap;
            }
            self.next_in = self.next_in.saturating_sub(1);
            let band = self.band.band(noise(&mut self.seed), c.a1, c.a2, c.a3);
            *o = self.gain * band * (self.burst + c.tail * self.tail);
            self.burst *= c.kb;
            self.tail *= c.kt;
            c.advance(d);
        }
    }

    /// Every clap struck, and the last's fall and tail under −80 dB.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_nimble.clap.spent.143")
    )]
    pub(super) fn spent(&self) -> bool {
        self.struck >= self.claps.get()
            && self.burst < FLOOR
            && self.live.now.tail * self.tail < FLOOR
    }
}
