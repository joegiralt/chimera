// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Design sketches. A new reverb structure (or any DSP idea measured
//! against a reference) is prototyped here, in Rust, against the same
//! metrics as the real devices.
//!
//! BURST v2 (ADR 0095 § GATE and REVERSE): a float model of `rev/burst.rs`
//! at the 24 kHz ring, with the options under trial: PRE-DLY, the diffuser
//! after the taps, more allpasses, TAIL's damper, the end hit, ONSET, the
//! dense ramp. `model-fit VARIANT PROG …` fits a variant's knobs.

use crate::sig::resample_poly;
use chimera_core::dsp::reverb::ReverbType;
use std::f64::consts::PI;

mod fitting;
mod reverse_metrics;
mod variants;

pub use fitting::{compare, fit};
use variants::K;

const FS: f64 = 24_000.0;
/// The bus's half-band latency, 48 kHz samples (matched to the Rust render).
const LATENCY: usize = 34;
const BURST_MAX: usize = 19_200;
const DEC_G: f64 = 0.6;
const TAIL_G: f64 = 0.5;
const MAX_GAIN: f64 = 0.985;
const TAP_SEED: u32 = 0x5EED_0343;
/// DENSITY fades these taps in, in this order.
const FADE: [usize; 6] = [5, 6, 3, 8, 1, 10];

fn is_prime(n: u32) -> bool {
    n >= 2
        && (2..)
            .take_while(|i| i * i <= n)
            .all(|i| !n.is_multiple_of(i))
}

/// `parts::prime_ms`.
pub fn prime_ms(ms: f64) -> usize {
    let want = (ms as f32 * 24.0 + 0.5) as u32;
    let mut d = 0;
    loop {
        if is_prime(want - d) {
            return (want - d) as usize;
        }
        if is_prime(want + d) {
            return (want + d) as usize;
        }
        d += 1;
    }
}

const fn lcg(x: u32) -> u32 {
    x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223)
}

/// `n` taps' jitter (±`jit`, 0 at both ends) and sign, two LCG draws each.
/// `f32j` rounds the jitter to f32 as `burst::tap_table` does.
fn tap_table(n: usize, jit: f64, f32j: bool) -> Vec<(f64, f64)> {
    let mut x = TAP_SEED;
    (0..n)
        .map(|k| {
            x = lcg(x);
            let mut j = if k == 0 || k == n - 1 {
                0.0
            } else {
                ((x >> 8) as f64 / 16_777_216.0 * 2.0 - 1.0) * jit
            };
            if f32j {
                j = j as f32 as f64;
            }
            x = lcg(x);
            (j, if x >> 31 == 0 { 1.0 } else { -1.0 })
        })
        .collect()
}

/// A delay line read `d` back (d ≤ len).
struct Line {
    b: Vec<f64>,
    h: usize,
}

impl Line {
    fn new(n: usize) -> Self {
        Self {
            b: vec![0.0; n + 1],
            h: 0,
        }
    }
    fn at(&self, d: usize) -> f64 {
        let n = self.b.len();
        self.b[(self.h + n - d) % n]
    }
    fn push(&mut self, x: f64) {
        self.h = (self.h + 1) % self.b.len();
        self.b[self.h] = x;
    }
}

/// An allpass of `m` samples: `v = x − g z`, `y = z + g v`.
struct Ap {
    l: Line,
    m: usize,
}

impl Ap {
    fn new(m: usize) -> Self {
        Self { l: Line::new(m), m }
    }
    fn run(&mut self, x: f64, g: f64) -> f64 {
        let z = self.l.at(self.m - 1);
        let v = x - g * z;
        self.l.push(v);
        z + g * v
    }
}

fn one_pole(hz: f64) -> f64 {
    1.0 - (-2.0 * PI * hz / FS).exp()
}

/// What the model plays (EngineKnobs-like, plus the trial options).
#[derive(Clone, Debug)]
pub struct Ek {
    pub length_ms: f64,
    pub rt60_s: f64,
    pub tail: f64,
    pub regen: f64,
    pub tone_hz: f64,
    pub taps: f64,
    pub g: f64,
    pub pre_ms: f64,
    pub shape_db: f64,
    pub rising: bool,
    /// The allpasses' lengths after the input (v1) or after the sum (v2).
    pub diff_ms: Vec<f64>,
    /// TAIL's damper, Hz (0: none).
    pub tdamp_hz: f64,
    /// v2: the taps read the TONE'd send; the diffusers follow the sum.
    pub post: bool,
    /// v2 REVERSE: the ramp's tap count (0: the 12-tap DENSITY curve).
    pub n: usize,
    pub hit_db: f64,
    pub onset_ms: f64,
    /// Ramp taps as equal-weight steps (the unit's groups): 0 = a smooth curve.
    pub steps: usize,
    /// A ramp allpass chain after the taps, before the shared diffusers
    /// (the dense ramp's cheap stand-in), ms, at `ramp_g`.
    pub ramp_ms: Vec<f64>,
    pub ramp_g: f64,
    /// The post diffuser's share against the dry tap sum (1: all diffused).
    pub wet: f64,
    /// The ramp's curve exponent (1: straight in dB).
    pub gamma: f64,
    /// REGEN's darkening one-pole, Hz (0: none).
    pub regen_hz: f64,
}

/// `weights`: 12 taps, |shape| dB end to end, DENSITY's fade, Σw² = 1.
fn weights12(shape_db: f64, rising: bool, taps: f64, tab: &[(f64, f64)]) -> Vec<f64> {
    let nn = (taps - 6.0).clamp(0.0, 6.0);
    let step = 10f64.powf(-shape_db.abs() / 20.0 / 11.0);
    let mut w = [0.0; 12];
    let mut g = 1.0;
    for i in 0..12 {
        w[if rising { 11 - i } else { i }] = g;
        g *= step;
    }
    for (i, &k) in FADE.iter().enumerate() {
        w[k] *= ((nn - 0.8 * i as f64) * 0.5).clamp(0.0, 1.0);
    }
    let s = w.iter().map(|x| x * x).sum::<f64>().sqrt();
    w.iter().zip(tab).map(|(x, t)| x / s * t.1).collect()
}

fn tail_gain(rt: f64) -> f64 {
    let trip = (prime_ms(37.0) + prime_ms(11.0)) as f64;
    10f64.powf(-3.0 * trip / (rt.max(1e-3) * FS)).min(MAX_GAIN)
}

/// The engine at 24 kHz on the decimated send `u`.
pub fn render24(ek: &Ek, u: &[f64]) -> Vec<f64> {
    let a = one_pole(ek.tone_hz);
    let len_s = ek.length_ms * FS / 1000.0;
    let pre = (ek.pre_ms * FS / 1000.0).round() as usize;
    // Taps: offsets and weights; the hit apart.
    let (d, w, dh, wh): (Vec<usize>, Vec<f64>, usize, f64) = if ek.n == 0 {
        let tab = tap_table(12, 0.3, true);
        let mut d = vec![0usize];
        for k in 0..11 {
            let pl = (k as f64 + 1.0 + tab[k + 1].0) / 11.0;
            d.push((len_s * pl + 0.5).clamp(2.0, BURST_MAX as f64) as usize);
        }
        let d = d.into_iter().map(|x| x + pre).collect();
        (d, weights12(ek.shape_db, ek.rising, ek.taps, &tab), 0, 0.0)
    } else {
        let n = ek.n;
        let tab = tap_table(n, 0.3, false);
        let on = ek.onset_ms * FS / 1000.0;
        let span = len_s - 2.7 * FS / 1000.0 - on;
        let d: Vec<usize> = (0..n)
            .map(|k| {
                (on + span * (k as f64 + tab[k].0) / (n - 1) as f64 + 0.5)
                    .clamp(0.0, BURST_MAX as f64) as usize
                    + pre
            })
            .collect();
        // dB below the top: CURVE·(1 − x)^γ, x the tap's place 0 → 1.
        let mut w: Vec<f64> = (0..n)
            .map(|k| {
                let x = k as f64 / (n - 1) as f64;
                10f64.powf(-ek.shape_db.abs() * (1.0 - x).powf(ek.gamma) / 20.0)
            })
            .collect();
        if ek.steps > 0 {
            // Equal weights inside each step, the step's mean level.
            let per = n.div_ceil(ek.steps);
            for c in w.chunks_mut(per) {
                let m = (c.iter().map(|x| x * x).sum::<f64>() / c.len() as f64).sqrt();
                c.iter_mut().for_each(|x| *x = m);
            }
        }
        let s = w.iter().map(|x| x * x).sum::<f64>().sqrt();
        let w: Vec<f64> = w.iter().zip(&tab).map(|(x, t)| x / s * t.1).collect();
        let wh = w[n - 1].abs() * 10f64.powf(ek.hit_db / 20.0);
        let dh = (len_s + 0.5) as usize + pre;
        (d, w, dh, wh)
    };
    let dmax = d.iter().copied().max().unwrap_or(0).max(dh) + 2;
    let mut line = Line::new(dmax);
    let mut pre_ap: Vec<Ap> = ek.diff_ms.iter().map(|&m| Ap::new(prime_ms(m))).collect();
    let mut ramp_ap: Vec<Ap> = ek.ramp_ms.iter().map(|&m| Ap::new(prime_ms(m))).collect();
    let mut dec = [Ap::new(73), Ap::new(199), Ap::new(149)];
    let (td, tap_m) = (prime_ms(37.0), prime_ms(11.0));
    let mut tail_l = Line::new(td + 1);
    let mut tail_ap = Ap::new(tap_m);
    let gt = ek.tail * tail_gain(ek.rt60_s);
    let ta = if ek.tdamp_hz > 0.0 {
        one_pole(ek.tdamp_hz)
    } else {
        1.0
    };
    let ra = if ek.regen_hz > 0.0 {
        one_pole(ek.regen_hz)
    } else {
        1.0
    };
    let regen_at = if ek.n == 0 { d[11] } else { dh };
    let (mut tone, mut regen, mut tlp) = (0.0, 0.0, 0.0);
    let mut out = Vec::with_capacity(u.len());
    for &x in u {
        tone += a * (x - tone);
        let mut p = tone;
        if !ek.post {
            for ap in &mut pre_ap {
                p = ap.run(p, ek.g);
            }
        }
        // REGEN: the end tap through its one-pole back into the line.
        regen += ra * (line.at(regen_at - 1) - regen);
        let x0 = p + ek.regen * regen;
        line.push(x0);
        let mut s: f64 = d.iter().zip(&w).map(|(&di, wi)| wi * line.at(di)).sum();
        // TAIL: T = S + gt·LP(AP(T delayed D)).
        if gt > 0.0 {
            let y = tail_ap.run(tail_l.at(td - 1), TAIL_G);
            tlp += ta * (y - tlp);
            s += gt * tlp;
            tail_l.push(s);
        }
        for ap in &mut ramp_ap {
            s = ap.run(s, ek.ramp_g);
        }
        if ek.post {
            let dry = s;
            for ap in &mut pre_ap {
                s = ap.run(s, ek.g);
            }
            s = dry + ek.wet * (s - dry);
        }
        let c = dec[0].run(s, DEC_G);
        let y = 0.5 * (dec[1].run(c, DEC_G) + dec[2].run(c, DEC_G));
        out.push(y + wh * line.at(dh));
    }
    out
}

/// 48 kHz in, 48 kHz out, through the bus's 2:1 and its latency.
pub fn render(ek: &Ek, x: &[f64]) -> Vec<f64> {
    let u = resample_poly(x, 1, 2);
    let y = resample_poly(&render24(ek, &u), 2, 1);
    let mut o = vec![0.0; LATENCY];
    o.extend_from_slice(&y[..x.len() - LATENCY]);
    o
}

#[derive(Clone, Copy, PartialEq)]
enum Ty {
    Gate,
    Rev,
}

struct Variant {
    ty: Ty,
    /// The firmware's own TYPE (rendered through the real `FxBus`), not
    /// the float model.
    fw: Option<ReverbType>,
    dims: &'static [&'static str],
    sweep: usize,
    starts: usize,
    ek: fn(&K) -> Ek,
}

#[derive(Clone, Debug)]
pub struct RevM {
    hit_ms: f64,
    hit_db: f64,
    ramp: [f64; 4],
    on60: f64,
    on40: f64,
    fall_ms: f64,
    ned: [f64; 3],
    cen: f64,
    rt: [Option<f64>; 7],
}

struct RevR {
    hit_ms: f64,
    hit_db: f64,
    ramp: [f64; 4],
    on: [f64; 2],
    fall: f64,
    ned: [f64; 3],
    cen: f64,
    rt: [f64; 5],
}

#[cfg(test)]
mod tests;
