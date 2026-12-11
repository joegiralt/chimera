// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::dsp::fast_sin_turns;
use chimera_core::dsp::filter::FilterMode;
use chimera_core::dsp::voice_fx::fold;

use super::{Knobs, Machine, NoiseLayer, Swept, drive, fm_at};
use crate::drums::parts::*;

pub(super) struct ToneKick {
    body: Swept,
    amp: Decay,
    click: NoiseLayer,
    blip: Decay,
    drive: f32,
    harm: f32,
    vel: f32,
}

impl ToneKick {
    pub(super) fn new(k: Knobs, vel: f32, seed: u32) -> Self {
        Self {
            body: Swept::new(
                expo(k[0], 30.0, 120.0),
                48.0 * k[2],
                expo(k[3], 0.002, 0.12),
            ),
            amp: Decay::t60(expo(k[1], 0.08, 3.0)),
            click: NoiseLayer::new(seed, 0.006, FilterMode::Hp24, 2500.0, 0.1, 1.2 * k[4]),
            blip: Decay::t60(0.004),
            drive: k[5],
            harm: k[7],
            vel,
        }
        .started(k[6])
    }

    /// START: the body begins up to a quarter cycle in, a harder edge.
    fn started(mut self, start: f32) -> Self {
        self.body.ph = 0.25 * start;
        self
    }
}

impl Machine for ToneKick {
    fn block(&mut self, out: &mut Blk, fm: Option<&Blk>) {
        let c = self.click.block();
        let blip = 0.5 * self.click.level;
        for (i, o) in out.iter_mut().enumerate() {
            let b = self.body.tick(fm_at(fm, i));
            // HARMONICS: the second and third partials folded in.
            let h = self.harm
                * (0.5 * fast_sin_turns(2.0 * self.body.ph)
                    + 0.25 * fast_sin_turns(3.0 * self.body.ph));
            let x = 0.9 * (b + h) * self.amp.next() + c[i] + blip * self.blip.next();
            *o = 0.8 * self.vel * drive(x, self.drive);
        }
    }
}

pub(super) struct ToneSnare {
    lo: Swept,
    hi: Swept,
    amp: Decay,
    amp_hi: Decay,
    snap: NoiseLayer,
    drive: f32,
    vel: f32,
}

impl ToneSnare {
    pub(super) fn new(k: Knobs, vel: f32, seed: u32) -> Self {
        let f0 = expo(k[0], 100.0, 400.0);
        let t = expo(k[1], 0.04, 0.8);
        // INTERVAL (MORE): the upper head 1.2 to 1.77 up, 1.47 at 60.
        let bump = 12.0 * k[2];
        Self {
            lo: Swept::new(f0, bump, 0.008),
            hi: Swept::new(f0 * lin(k[6], 1.2, 1.7716), bump, 0.008),
            amp: Decay::t60(t),
            amp_hi: Decay::t60(0.6 * t),
            snap: NoiseLayer::new(
                seed,
                expo(k[4], 0.03, 0.6),
                FilterMode::Bp12,
                expo(k[5], 800.0, 9000.0),
                0.0,
                0.35 * k[3],
            ),
            drive: k[7],
            vel,
        }
    }
}

impl Machine for ToneSnare {
    fn block(&mut self, out: &mut Blk, fm: Option<&Blk>) {
        let n = self.snap.block();
        for (i, o) in out.iter_mut().enumerate() {
            let m = fm_at(fm, i);
            let b = 0.5 * self.lo.tick(m) * self.amp.next()
                + 0.3 * self.hi.tick(m) * self.amp_hi.next();
            let x = b + n[i];
            *o = self.vel
                * if self.drive > 0.0 {
                    0.8 * drive(x, self.drive)
                } else {
                    x
                };
        }
    }
}

pub(super) struct ToneTom {
    body: Swept,
    slow: Decay,
    fast: Decay,
    damp: f32,
    noise: NoiseLayer,
    drive: f32,
    hard: f32,
    vel: f32,
}

impl ToneTom {
    pub(super) fn new(k: Knobs, vel: f32, seed: u32) -> Self {
        let f0 = expo(k[0], 50.0, 400.0);
        let t = expo(k[1], 0.08, 2.0);
        Self {
            body: Swept::new(f0, 24.0 * k[2], expo(k[3], 0.004, 0.3)),
            slow: Decay::t60(t),
            fast: Decay::t60(0.2 * t),
            damp: k[5],
            noise: NoiseLayer::new(
                seed,
                0.05,
                FilterMode::Lp12,
                // Never under 3 kHz, NOISE to 1.2 (chimera-releases#25).
                (4.0 * f0).clamp(3_000.0, 12_000.0),
                0.0,
                1.2 * k[4],
            ),
            drive: k[6],
            hard: k[7],
            vel,
        }
    }
}

impl Machine for ToneTom {
    fn block(&mut self, out: &mut Blk, fm: Option<&Blk>) {
        let n = self.noise.block();
        for (i, o) in out.iter_mut().enumerate() {
            let a = (1.0 - self.damp) * self.slow.next() + self.damp * self.fast.next();
            let x = 0.85 * self.body.tick(fm_at(fm, i)) * a + n[i];
            // DRIVE through SOFT; DRIVE TYPE leans it into FOLD's harder edge.
            *o = self.vel
                * if self.drive > 0.0 {
                    let s = 0.8 * drive(x, self.drive);
                    let f = 0.7
                        * fold::curve(
                            x * (1.0 + 2.0 * self.drive),
                            [0.3 + 0.7 * self.drive, 0.5, fold::UNITY_LEVEL],
                        );
                    s + self.hard * (f - s)
                } else {
                    x
                };
        }
    }
}

/// Two pinged modes (CLEAN band-passes rung by a click) and a click.
pub(super) struct ToneRim {
    m1: Flt,
    m2: Flt,
    f1: f32,
    f2: f32,
    click_hp: Flt,
    amp: Decay,
    click: f32,
    noise: NoiseLayer,
    first: bool,
    gain: f32,
    vel: f32,
}

impl ToneRim {
    pub(super) fn new(k: Knobs, vel: f32, seed: u32) -> Self {
        let f1 = expo(k[0], 250.0, 1500.0);
        let f2 = (f1 * lin(k[2], 1.4, 3.2)).min(16_000.0);
        let res = lin(k[4], 0.80, 0.97);
        Self {
            m1: Flt::clean(FilterMode::Bp12, f1, res),
            m2: Flt::clean(FilterMode::Bp12, f2, res),
            f1,
            f2,
            click_hp: Flt::clean(FilterMode::Hp24, 3000.0, 0.0),
            amp: Decay::t60(expo(k[1], 0.01, 0.4)),
            click: k[3],
            noise: NoiseLayer::new(seed, 0.004, FilterMode::Bp12, 3500.0, 0.2, 2.0 * k[5]),
            first: true,
            gain: 1.0,
            vel,
        }
    }
}

impl Machine for ToneRim {
    fn block(&mut self, out: &mut Blk, _fm: Option<&Blk>) {
        let n = self.noise.block();
        let mut ex = n;
        if core::mem::take(&mut self.first) {
            for (i, s) in ex.iter_mut().enumerate().take(4) {
                *s += [1.0, 0.6, -0.4, -0.2][i] * 6.0;
            }
        }
        let (mut a, mut b, mut c) = (ex, ex, ex);
        self.m1.run(&mut a, self.f1);
        self.m2.run(&mut b, self.f2);
        for s in c.iter_mut() {
            *s *= self.click * 0.15;
        }
        self.click_hp.run(&mut c, 3000.0);
        for (i, o) in out.iter_mut().enumerate() {
            *o = self.vel * self.gain * ((0.6 * a[i] + 0.4 * b[i]) * self.amp.next() + c[i]);
        }
    }
}
