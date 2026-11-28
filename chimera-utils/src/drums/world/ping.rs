// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::hz;
use crate::drums::machines::{Knobs, Machine, NoiseLayer, drive};
use crate::drums::parts::*;
use chimera_core::dsp::fast_sin_turns;
use chimera_core::dsp::filter::{FilterKind, FilterMode};

// ----------------------------------------------------------- FILTER PING

/// FILTER PING: PITCH · DECAY · SWEEP · DRIVE · NOISE · TYPE | SWEEP TIME
/// · WIDTH. A short pulse (and a breath of noise) strikes one of our
/// filters near self-oscillation: CLEAN's band-pass, LADDER's or the
/// 2040's four-pole low-pass. DECAY sets its RES (its ring's length),
/// SWEEP drops the cutoff from up to two octaves over, DRIVE pushes the
/// strike into the filter's own saturation and the FX slot's SOFT.
pub(super) struct Ping {
    f: Flt,
    hz0: f32,
    sweep: f32,
    tau: f32,
    pulse: u32,
    amp: f32,
    noise: Option<NoiseLayer>,
    drive: f32,
    /// The TYPE's output level (each rings at its own height).
    level: f32,
    n: u32,
    /// Holds the hit's end where RES rings on (CLEAN past 0.95).
    pub(super) env: Decay,
    gain: f32,
}

/// TYPE's three: the filter, its mode, RES at DECAY 0 and 1 (each ring
/// at E3 from ~36 ms to ~2.7 s on CLEAN, ~0.1 to ~1.4 s on the four-poles,
/// measured: `ring_lengths`), output level (each peaks near −6 dBFS).
const PING_TYPES: [(FilterKind, FilterMode, f32, f32, f32); 3] = [
    (FilterKind::Svf, FilterMode::Bp12, 0.80, 0.948, 2.5),
    (FilterKind::Ladder, FilterMode::Lp24, 0.75, 0.935, 18.0),
    (FilterKind::K2040, FilterMode::Lp24, 0.75, 0.935, 18.0),
];

pub(super) fn ping(k: Knobs, vel: f32, seed: u32) -> Ping {
    let (kind, mode, lo, hi, level) = PING_TYPES[((k[5] * 3.0) as usize).min(2)];
    let d = k[1];
    let res = lin(1.0 - (1.0 - d) * (1.0 - d), lo, hi);
    let hz0 = hz(k[0]);
    let drive = expo(k[3], 1.0, 8.0);
    Ping {
        f: Flt::new(kind, mode, hz0 * (2.0 * k[2]).exp2(), res),
        hz0,
        sweep: 2.0 * k[2],
        tau: expo(k[6], 0.004, 0.3),
        pulse: (expo(k[7], 0.000_2, 0.004) * FS).max(1.0) as u32,
        amp: vel,
        // CLEAN's band-pass rings quieter as its Q rises.
        level: level
            * if kind == FilterKind::Svf {
                1.0 + 1.7 * d
            } else {
                1.0
            },
        noise: (k[4] > 0.0).then(|| {
            NoiseLayer::new(
                seed,
                expo(k[4], 0.01, 0.08),
                FilterMode::Bp12,
                hz0 * 4.0,
                0.1,
                0.3 * k[4] * vel,
            )
        }),
        drive,
        n: 0,
        env: Decay::t60(expo(d, 0.2, 4.0)),
        gain: 0.9,
    }
}

impl Machine for Ping {
    fn block(&mut self, out: &mut Blk, fm: Option<&Blk>) {
        let mut x = self.noise.as_mut().map_or([0.0; B], |n| n.block());
        let l = self.pulse as f32;
        for (i, s) in x.iter_mut().enumerate() {
            let n = self.n + i as u32;
            if n < self.pulse {
                // A half-sine of full height: WIDTH widens and softens it.
                *s += fast_sin_turns(0.5 * (n as f32 + 0.5) / l);
            }
            *s *= self.amp * self.drive;
        }
        self.n += B as u32;
        let t = self.n as f32 / FS;
        let m = fm.map_or(1.0, |b| (1.0 + 4.0 * b[B - 1]).max(0.01));
        let hz = self.hz0 * (self.sweep * (-t / self.tau).exp()).exp2() * m;
        self.f.run(&mut x, hz);
        let post = (self.drive - 1.0) / 7.0;
        for (o, v) in out.iter_mut().zip(&x) {
            let u = self.level * self.env.next() * v;
            let y = if post > 0.0 { drive(u, post) } else { u };
            *o = self.gain * y.tanh();
        }
    }
}
