// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::dsp::filter::FilterMode;

use super::{Knobs, Machine};
use crate::drums::parts::*;

// ---------------------------------------------------------------- burst

/// Noise under a schedule of bursts or grains, through a band-pass:
/// TONE CLAP and BODY SHAKER.
pub(super) struct Burst {
    hiss: Hiss,
    rng: Lcg,
    bp: Flt,
    hz: f32,
    /// Clap: burst onsets (samples) and the tail's start.
    onsets: Vec<u32>,
    burst: f32,
    tail_at: u32,
    tail: Decay,
    tail_level: f32,
    /// Shaker: grains a sample, the shake's length and its peak's place.
    density: f32,
    shake_len: f32,
    peak: f32,
    grain: Decay,
    grain_k: f32,
    shaker: bool,
    n: u32,
    env: f32,
    /// ROOM TONE: the tail's one-pole low-pass coefficient (1 open) and
    /// its state.
    room: f32,
    room_lp: f32,
    /// SHAKER's HARDNESS: dry grains over the band (above ½), a low-pass
    /// on them (below).
    hard: f32,
    hard_lp: f32,
    gain: f32,
    vel: f32,
}

impl Burst {
    pub(super) fn clap(k: Knobs, vel: f32, seed: u32) -> Self {
        let mut rng = Lcg(seed ^ 0x5eed);
        let claps = 1 + (k[2] * 7.0).round() as u32;
        let spread = expo(k[3], 0.004, 0.03) * FS;
        let mut onsets = Vec::new();
        let mut t = 0.0f32;
        for _ in 0..claps {
            onsets.push(t as u32);
            t += spread * (1.0 + 0.25 * rng.next());
        }
        let tail_at = *onsets.last().unwrap();
        let hz = expo(k[0], 500.0, 4000.0);
        Self {
            hiss: Hiss::new(seed),
            rng,
            bp: Flt::clean(FilterMode::Bp12, hz, 0.9 * k[5]),
            hz,
            onsets,
            burst: libm::expf(-1.0 / (expo(1.0 - k[6], 0.15, 0.8) * spread)),
            tail_at,
            tail: Decay::t60(expo(k[1], 0.05, 1.0)),
            tail_level: k[4],
            density: 0.0,
            shake_len: 0.0,
            peak: 0.0,
            grain: Decay::t60(1.0),
            grain_k: 0.0,
            shaker: false,
            n: 0,
            env: 0.0,
            room: 1.0 - libm::expf(-core::f32::consts::TAU * expo(k[7], 400.0, 24_000.0) / FS),
            room_lp: 0.0,
            hard: 0.5,
            hard_lp: 0.0,
            gain: 0.6,
            vel,
        }
    }

    pub(super) fn shaker(k: Knobs, vel: f32, seed: u32) -> Self {
        let mut c = Self::clap([0.5; 8], vel, seed);
        c.onsets.clear();
        c.shaker = true;
        c.density = expo(k[0], 100.0, 3000.0) / FS;
        c.shake_len = expo(k[1], 0.03, 0.5) * FS;
        c.grain_k = per_sample(expo(k[2], 0.0002, 0.003));
        c.hz = expo(k[3], 2000.0, 12_000.0);
        c.peak = lin(k[4], 0.05, 0.7);
        c.bp = Flt::clean(FilterMode::Bp12, c.hz, 0.9 * k[5]);
        c.hard = k[6];
        c.room = 1.0;
        c.gain = 0.8;
        c
    }
}

impl Machine for Burst {
    fn block(&mut self, out: &mut Blk, _fm: Option<&Blk>) {
        let mut x = self.hiss.block();
        for s in x.iter_mut() {
            let e = if self.shaker {
                let u = self.n as f32 / self.shake_len;
                let shape = if u < self.peak {
                    u / self.peak
                } else if u < 1.0 {
                    let d = (1.0 - u) / (1.0 - self.peak);
                    d * d
                } else {
                    0.0
                };
                if self.rng.unit() < self.density * shape.sqrt() {
                    self.grain.v = 0.4 + 0.6 * self.rng.unit();
                }
                self.grain.v *= self.grain_k;
                self.grain.v * shape
            } else {
                if self.onsets.contains(&self.n) {
                    self.env = 1.0;
                }
                self.env *= self.burst;
                let t = if self.n >= self.tail_at {
                    self.tail_level * self.tail.next()
                } else {
                    0.0
                };
                let e = self.env.max(0.6 * t);
                // ROOM TONE darkens the tail's share alone.
                self.room_lp += self.room * (*s - self.room_lp);
                let w = if e > 0.0 { 0.6 * t / e } else { 0.0 };
                *s += w * (self.room_lp - *s);
                e
            };
            *s *= e;
            self.n += 1;
        }
        let dry = x;
        self.bp.run(&mut x, self.hz);
        let (wet, lpk) = if self.hard >= 0.5 {
            (2.0 * (self.hard - 0.5), 1.0)
        } else {
            (0.0, expo(2.0 * self.hard, 0.05, 1.0))
        };
        for ((o, v), d) in out.iter_mut().zip(&x).zip(&dry) {
            self.hard_lp += lpk * (v - self.hard_lp);
            *o = self.vel * self.gain * (self.hard_lp + 0.25 * wet * d);
        }
    }
}
