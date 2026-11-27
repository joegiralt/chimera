// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::dsp::fast_sin_turns;
use chimera_core::dsp::filter::FilterMode;

use super::{Knobs, Machine, Swept, drive, fm_at};
use crate::drums::parts::*;

// ---------------------------------------------------------------- metal

/// The 808-style six square frequencies (the circuit's published values),
/// and SPREAD's own detune away from them.
const METAL: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];
const SPREAD: [f32; 6] = [0.0, 0.31, -0.17, 0.47, 0.83, -0.29];

/// Six squares (once a Part on the unit; one per hit here) and band-passes.
pub(super) struct Metal {
    sq: [Pulse; 6],
    hz: [f32; 6],
    bps: Vec<(Flt, f32, f32)>,
    hp: Flt,
    hp_hz: f32,
    lp: Option<(Flt, f32)>,
    amp: Decay,
    fast: Decay,
    hiss: Hiss,
    noise: f32,
    shimmer: f32,
    t: f32,
    vel: f32,
    gain: f32,
}

impl Metal {
    fn bank(pitch: f32, spread: f32) -> [f32; 6] {
        let r = libm::exp2f(lin(pitch, -24.0, 24.0) / 12.0);
        core::array::from_fn(|i| METAL[i] * r * (1.0 + spread * SPREAD[i]))
    }

    pub(super) fn hat(k: Knobs, vel: f32, seed: u32) -> Self {
        let tone = expo(k[2], 3000.0, 14_000.0);
        let res = 0.9 * k[4];
        Self {
            sq: core::array::from_fn(|_| Pulse::new(0.0)),
            hz: Self::bank(k[0], k[3]),
            bps: vec![
                (Flt::clean(FilterMode::Bp12, tone, res), tone, 0.6),
                (
                    Flt::clean(FilterMode::Bp12, tone * 0.68, res),
                    tone * 0.68,
                    0.4,
                ),
            ],
            hp: Flt::clean(FilterMode::Hp24, tone * expo(k[6], 0.25, 1.0), 0.0),
            hp_hz: tone * expo(k[6], 0.25, 1.0),
            lp: (k[7] < 1.0).then(|| {
                let hz = expo(k[7], 2000.0, 20_000.0);
                (Flt::clean(FilterMode::Lp12, hz, 0.0), hz)
            }),
            amp: Decay::t60(expo(k[1], 0.02, 1.5)),
            fast: Decay::t60(0.01),
            hiss: Hiss::new(seed),
            noise: 0.5 * k[5],
            shimmer: 0.0,
            t: 0.0,
            vel,
            gain: 5.5 * (1.0 - 0.7 * k[4]),
        }
    }

    pub(super) fn cymbal(k: Knobs, vel: f32, seed: u32) -> Self {
        let tone = expo(k[2], 2500.0, 12_000.0);
        let res = 0.9 * k[4];
        Self {
            sq: core::array::from_fn(|_| Pulse::new(0.0)),
            hz: Self::bank(k[0], k[3]),
            bps: vec![
                (Flt::clean(FilterMode::Bp12, tone, res), tone, 0.45),
                (
                    Flt::clean(FilterMode::Bp12, tone * 0.6, res),
                    tone * 0.6,
                    0.35,
                ),
                (
                    Flt::clean(
                        FilterMode::Bp12,
                        (tone * lin(k[7], 1.1, 1.6)).min(18_000.0),
                        res,
                    ),
                    (tone * lin(k[7], 1.1, 1.6)).min(18_000.0),
                    0.5 * k[6],
                ),
            ],
            hp: Flt::clean(FilterMode::Hp24, tone * 0.35, 0.0),
            hp_hz: tone * 0.35,
            lp: None,
            amp: Decay::t60(expo(k[1], 0.2, 5.0)),
            fast: Decay::t60(0.03),
            hiss: Hiss::new(seed),
            noise: 0.15,
            shimmer: k[5],
            t: 0.0,
            vel,
            gain: 2.8 * (1.0 - 0.5 * k[4]),
        }
    }
}

impl Machine for Metal {
    fn block(&mut self, out: &mut Blk, _fm: Option<&Blk>) {
        let n = self.hiss.block();
        let mut x = [0.0; B];
        // SHIMMER: two slow LFOs detune the squares (±1.5 %) and sway the
        // band-passes' weights; once a block.
        self.t += B as f32 / FS;
        let l1 = fast_sin_turns(4.3 * self.t);
        let l2 = fast_sin_turns(6.1 * self.t + 0.3);
        let det = 0.015 * self.shimmer;
        for (i, s) in x.iter_mut().enumerate() {
            let mut sum = 0.0;
            for (j, (o, &hz)) in self.sq.iter_mut().zip(&self.hz).enumerate() {
                let d = if j % 2 == 0 { l1 } else { l2 };
                sum += o.tick(hz * (1.0 + det * d));
            }
            *s = sum * (1.0 / 6.0) + self.noise * n[i];
        }
        let mut y = [0.0; B];
        for (j, (f, hz, w)) in self.bps.iter_mut().enumerate() {
            let mut b = x;
            f.run(&mut b, *hz);
            let sway = 1.0 + 0.5 * self.shimmer * if j % 2 == 0 { l1 } else { l2 };
            for (o, v) in y.iter_mut().zip(&b) {
                *o += *w * sway * v;
            }
        }
        self.hp.run(&mut y, self.hp_hz);
        if let Some((f, hz)) = &mut self.lp {
            f.run(&mut y, *hz);
        }
        for (o, v) in out.iter_mut().zip(&y) {
            let a = 0.8 * self.amp.next() + 0.2 * self.fast.next();
            *o = self.vel * self.gain * v * a;
        }
    }
}

/// Two of VA's pulses, a band-pass and SOFT.
pub(super) struct Cowbell {
    p: [Pulse; 2],
    hz: [f32; 2],
    bp: Flt,
    tone: f32,
    slow: Decay,
    fast: Decay,
    drive: f32,
    damp: f32,
    bump: Decay,
    bump_oct: f32,
    vel: f32,
}

impl Cowbell {
    pub(super) fn new(k: Knobs, vel: f32) -> Self {
        let f = expo(k[0], 300.0, 1200.0);
        let tone = expo(k[3], 600.0, 6000.0);
        Self {
            p: [Pulse::new(0.0), Pulse::new(0.0)],
            hz: [f, f * lin(k[2], 1.2, 1.8)],
            bp: Flt::clean(FilterMode::Bp12, tone, 0.85 * k[4]),
            tone,
            slow: Decay::t60(expo(k[1], 0.08, 1.5)),
            fast: Decay::t60(0.05),
            drive: k[5],
            damp: k[6],
            bump: Decay::tau(0.006),
            bump_oct: k[7],
            vel,
        }
    }
}

impl Machine for Cowbell {
    fn block(&mut self, out: &mut Blk, fm: Option<&Blk>) {
        let mut x = [0.0; B];
        for (i, s) in x.iter_mut().enumerate() {
            // BUMP: up to an octave above, falling in 6 ms.
            let m = fm_at(fm, i) * libm::exp2f(self.bump_oct * self.bump.next());
            *s = 0.5 * (self.p[0].tick(self.hz[0] * m) + self.p[1].tick(self.hz[1] * m));
        }
        self.bp.run(&mut x, self.tone);
        for (o, v) in out.iter_mut().zip(&x) {
            let a = self.damp * self.fast.next() + (1.0 - self.damp) * self.slow.next();
            *o = 0.8 * self.vel * drive(1.6 * v * a, self.drive);
        }
    }
}

/// Tambourine and jingles: the metal bank's squares, rung higher and
/// narrower, gated by SHAKER's particles (each a jingle pair colliding);
/// HEAD a frame drum's thump under them.
pub(super) struct Jingle {
    sq: [Pulse; 6],
    hz: [f32; 6],
    bps: [(Flt, f32, f32); 2],
    hp: Flt,
    rng: Lcg,
    hiss: Hiss,
    /// Particles a sample at the gesture's peak, its length and the peak's
    /// place (0..1), each particle's fall.
    density: f32,
    len: f32,
    peak: f32,
    env: f32,
    env_k: f32,
    head: Swept,
    head_amp: Decay,
    head_level: f32,
    n: u32,
    vel: f32,
}

impl Jingle {
    pub(super) fn new(k: Knobs, vel: f32, seed: u32) -> Self {
        let tone = expo(k[4], 5000.0, 14_000.0);
        let res = lin(k[5], 0.5, 0.95);
        Self {
            sq: core::array::from_fn(|_| Pulse::new(0.0)),
            hz: Metal::bank(lin(k[0], 0.25, 1.0), k[7]).map(|f| 2.0 * f),
            bps: [
                (Flt::clean(FilterMode::Bp12, tone, res), tone, 0.6),
                (
                    Flt::clean(FilterMode::Bp12, (tone * 1.42).min(19_000.0), res),
                    (tone * 1.42).min(19_000.0),
                    0.4,
                ),
            ],
            hp: Flt::clean(FilterMode::Hp24, 3000.0, 0.0),
            rng: Lcg(seed ^ 0x7A3B),
            hiss: Hiss::new(seed),
            density: expo(k[2], 300.0, 6000.0) / FS,
            len: expo(k[1], 0.05, 1.0) * FS,
            peak: lin(k[3], 0.0, 0.6),
            env: 1.0,
            env_k: per_sample(expo(k[5], 0.02, 0.12)),
            head: Swept::new(expo(k[0], 120.0, 300.0), 3.0, 0.01),
            head_amp: Decay::t60(0.12),
            head_level: 0.7 * k[6],
            n: 0,
            vel,
        }
    }
}

impl Machine for Jingle {
    fn block(&mut self, out: &mut Blk, fm: Option<&Blk>) {
        let nz = self.hiss.block();
        let mut x = [0.0; B];
        for (i, s) in x.iter_mut().enumerate() {
            let u = self.n as f32 / self.len;
            let shape = if u < self.peak {
                0.4 + 0.6 * u / self.peak
            } else if u < 1.0 {
                let d = (1.0 - u) / (1.0 - self.peak);
                d * d
            } else {
                0.0
            };
            if self.rng.unit() < self.density * shape {
                self.env = (self.env + 0.3 + 0.5 * self.rng.unit()).min(1.5);
            }
            self.env *= self.env_k;
            let mut sum = 0.0;
            for (o, &hz) in self.sq.iter_mut().zip(&self.hz) {
                sum += o.tick(hz * fm_at(fm, i));
            }
            *s = self.env * (sum * (1.0 / 6.0) + 0.3 * nz[i]);
            self.n += 1;
        }
        let mut y = [0.0; B];
        for (f, hz, w) in self.bps.iter_mut() {
            let mut b = x;
            f.run(&mut b, *hz);
            for (o, v) in y.iter_mut().zip(&b) {
                *o += *w * v;
            }
        }
        self.hp.run(&mut y, 3000.0);
        for (o, v) in out.iter_mut().zip(&y) {
            let h = self.head_level * self.head.tick(1.0) * self.head_amp.next();
            *o = self.vel * (0.5 * v + h);
        }
    }
}
