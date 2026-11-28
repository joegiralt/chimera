// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The measures, fits and stimuli the Kobol lab read the recorded takes
//! with (`kobol.rs`, `kab.rs`, `kexp.rs` on `exp-circuit-lab`): harmonic
//! analysis, the Kobol's own VCO as a wave table, response-shape fits, the
//! self-oscillation note finder, the drive steps, the phrases' sequences
//! and envelopes, and the A/B's jobs.
//!
//! The takes (20-channel f32 WAVs from the MOTU, the Kobol on input 5)
//! never enter the repo: `session()` reads their directory from
//! `KOBOL_DIR`. What the lab derived from them and wrote down (the sweeps'
//! FREQ tracks, the phrases' fitted patches) is in
//! `docs/ssm2040_kobol/compare-*.md` and read from there.
//!
//! Every renderer is a closure `(x, fc, res_or_k) → y` at 48 kHz, so any
//! model (the circuit, EXP-C, the firmware's 2040) can be read the same
//! way.

use crate::FS;
use crate::util::sig::fft;
use rustfft::num_complex::Complex64;
use std::f64::consts::PI;
use std::path::PathBuf;

mod ab;
mod phrases;
mod responses;

pub use ab::{
    DRIVE, Job, circuit_ratio, drive_job, note_index, phrase_job, ring_ratio, selfosc_job,
    sweep_job, sweep_track, tune_to,
};
pub use phrases::{
    Gate, Patch, Phrase, Step, ads, events, fit_phrase, phrase, phrase_patch, phrase_seeds,
    phrase_start, sequence,
};
pub use responses::{
    FLEN, FMAX, Note, Shape, best_fc, centroid_err, fc_grid, fit_lin4, frames, gate_of, interp_log,
    lin4, loud_rms, ltrack, masked, osc_notes, osc_summary, phrase_err, res_grid, response_table,
    ring_over, shape_err, shape_lsd, shape_of, steps, take_f0,
};

/// A renderer: `x`, FREQ (Hz) and RES or `k` per sample → output.
pub type Render<'a> = &'a dyn Fn(&[f64], &dyn Fn(usize) -> f64, &dyn Fn(usize) -> f64) -> Vec<f64>;

/// The lab's sweeps' FREQ tracks and fit tables (`kobol sweeps`).
pub const SWEEPS_MD: &str = include_str!("../../docs/ssm2040_kobol/compare-sweeps.md");
/// The phrases' fitted patches (`kobol phrases`).
pub const PHRASES_MD: &str = include_str!("../../docs/ssm2040_kobol/compare-phrases.md");

/// The takes' directory, from `KOBOL_DIR` (the maintainer's is
/// an external dir of recorded takes), if it is set and exists.
pub fn session() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("KOBOL_DIR")?);
    p.is_dir().then_some(p)
}

/// Input 5 of a 20-channel f32 take in `dir`, raw after `data`.
pub fn load(dir: &std::path::Path, name: &str) -> Result<Vec<f64>, String> {
    let p = dir.join(format!("{name}.wav"));
    let b = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let d = b
        .windows(4)
        .position(|w| w == b"data")
        .ok_or("no data chunk")?;
    let body = &b[d + 8..];
    let ch = 20;
    let n = body.len() / (4 * ch);
    Ok((0..n)
        .map(|i| {
            let o = (i * ch + 4) * 4;
            f64::from(f32::from_le_bytes([
                body[o],
                body[o + 1],
                body[o + 2],
                body[o + 3],
            ]))
        })
        .collect())
}

/// `x` from `t0` to `t1` s.
pub fn seg(x: &[f64], t0: f64, t1: f64) -> &[f64] {
    &x[(t0 * FS) as usize..((t1 * FS) as usize).min(x.len())]
}

/// Blackman-Harris, 4 term.
pub fn bh(n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| {
            let t = 2.0 * PI * i as f64 / (n - 1) as f64;
            0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos()
        })
        .collect()
}

/// Amplitude of the sinusoid at `f` in windowed `x` (a sine of peak A
/// reads A).
pub fn amp_at(x: &[f64], w: &[f64], f: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    let dw = 2.0 * PI * f / FS;
    let (c, s) = (dw.cos(), dw.sin());
    let (mut cr, mut ci) = (1.0f64, 0.0f64);
    for (i, (&v, &wi)) in x.iter().zip(w).enumerate() {
        re += v * wi * cr;
        im -= v * wi * ci;
        let t = cr * c - ci * s;
        ci = cr * s + ci * c;
        cr = t;
        if i % 1024 == 1023 {
            let m = (cr * cr + ci * ci).sqrt();
            cr /= m;
            ci /= m;
        }
    }
    2.0 * (re * re + im * im).sqrt() / w.iter().sum::<f64>()
}

/// Complex amplitude at `f` (a sine of peak A reads |A|), phase re the
/// segment's first sample.
pub fn c_at(x: &[f64], w: &[f64], f: f64) -> Complex64 {
    let (mut re, mut im) = (0.0, 0.0);
    let dw = 2.0 * PI * f / FS;
    for (i, (&v, &wi)) in x.iter().zip(w).enumerate() {
        let a = dw * i as f64;
        re += v * wi * a.cos();
        im -= v * wi * a.sin();
    }
    Complex64::new(re, im) * (2.0 / w.iter().sum::<f64>())
}

/// Magnitude spectrum of Blackman-Harris-windowed `x`, zero-padded to `n`.
pub fn mag(x: &[f64], n: usize) -> Vec<f64> {
    let w = bh(x.len());
    let mut b = vec![0.0; n];
    for i in 0..x.len().min(n) {
        b[i] = x[i] * w[i];
    }
    let s = w.iter().sum::<f64>();
    fft(&b)[..n / 2]
        .iter()
        .map(|c| 2.0 * c.norm() / s)
        .collect()
}

/// The loudest bin of `m` (an `n`-point spectrum) between `lo` and `hi`
/// Hz, refined by a log-parabola: (Hz, amplitude).
fn peak_in(m: &[f64], n: usize, lo: f64, hi: f64) -> (f64, f64) {
    let df = FS / n as f64;
    let (a, b) = ((lo / df) as usize, ((hi / df) as usize).min(m.len() - 2));
    let k = (a.max(1)..=b)
        .max_by(|&i, &j| m[i].total_cmp(&m[j]))
        .unwrap_or(1);
    let (l, c, r) = (m[k - 1].ln(), m[k].ln(), m[k + 1].ln());
    let d = 0.5 * (l - r) / (l - 2.0 * c + r);
    ((k as f64 + d) * df, m[k])
}

/// f0 near `guess`, refined on harmonic `h`.
pub fn f0_near(x: &[f64], guess: f64, h: usize) -> f64 {
    let n = (x.len() * 4).next_power_of_two();
    let m = mag(x, n);
    let (f1, _) = peak_in(&m, n, guess * 0.8, guess * 1.2);
    let (fh, _) = peak_in(&m, n, f1 * h as f64 - f1 * 0.3, f1 * h as f64 + f1 * 0.3);
    fh / h as f64
}

/// The loudest partial, 20 Hz – 15 kHz (self-oscillation): (Hz, amplitude).
pub fn f_peak(x: &[f64]) -> (f64, f64) {
    let n = (x.len() * 4).next_power_of_two();
    let m = mag(x, n);
    peak_in(&m, n, 20.0, 15_000.0)
}

pub fn rms(x: &[f64]) -> f64 {
    (x.iter().map(|v| v * v).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

pub use crate::util::measure::db;

/// Harmonic amplitudes 1..=n of `x` at `f0` (those under 23 kHz).
pub fn harmonics(x: &[f64], f0: f64, n: usize) -> Vec<f64> {
    let w = bh(x.len());
    (1..=n)
        .filter(|&k| k as f64 * f0 < 23_000.0)
        .map(|k| amp_at(x, &w, k as f64 * f0))
        .collect()
}

/// H2…H5 of `y` at `f` re H1 (dBc), and H1 itself: `kexp`'s report.
pub fn hreport(y: &[f64], f: f64) -> (f64, [f64; 4]) {
    let w = bh(y.len());
    let h: Vec<f64> = (1..=5).map(|k| amp_at(y, &w, k as f64 * f)).collect();
    (h[0], std::array::from_fn(|i| db(h[i + 1]) - db(h[0])))
}

/// A periodic wave as harmonic amplitudes and phases (index 0 = H1).
#[derive(Clone)]
pub struct Wave {
    pub amp: Vec<f64>,
    pub ph: Vec<f64>,
}

impl Wave {
    /// A plain band-limited saw (sine phases), peak about 1.
    pub fn saw() -> Self {
        Wave {
            amp: (1..=800).map(|k| 2.0 / PI / k as f64).collect(),
            ph: vec![0.0; 800],
        }
    }

    /// The Kobol's own VCO, read off a held note: H_k re H1's phase.
    pub fn measured(x: &[f64], f0: f64) -> Self {
        let w = bh(x.len());
        let n = (22_000.0 / f0) as usize;
        let c: Vec<Complex64> = (1..=n).map(|k| c_at(x, &w, k as f64 * f0)).collect();
        let p1 = c[0].arg();
        Wave {
            amp: c.iter().map(|v| v.norm()).collect(),
            ph: c
                .iter()
                .enumerate()
                .map(|(i, v)| v.arg() - (i + 1) as f64 * p1)
                .collect(),
        }
    }

    /// One period at `f0` (harmonics under 20 kHz) on 2^16 points at peak
    /// 1, and its harmonic amplitudes at that peak.
    pub fn table(&self, f0: f64) -> (Vec<f64>, Vec<f64>) {
        let n = 1 << 16;
        let kmax = ((20_000.0 / f0) as usize).min(self.amp.len());
        // Each harmonic by its own rotation: exact to ~1e-12 on 2^16.
        let mut t = vec![0.0; n];
        for k in 0..kmax {
            let (a, p) = (self.amp[k], self.ph[k]);
            let d = 2.0 * PI * (k + 1) as f64 / n as f64;
            for (i, v) in t.iter_mut().enumerate() {
                *v += a * (d * i as f64 + p).cos();
            }
        }
        let pk = t.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        t.iter_mut().for_each(|v| *v /= pk);
        (t, self.amp[..kmax].iter().map(|a| a / pk).collect())
    }
}

/// Read a table at `f(i)` Hz (cubic Hermite), `n` samples.
pub fn play(t: &[f64], f: &dyn Fn(usize) -> f64, n: usize) -> Vec<f64> {
    let m = t.len();
    let mut ph = 0.0f64;
    (0..n)
        .map(|i| {
            let p = ph * m as f64;
            let j = p.floor() as usize;
            let u = p - j as f64;
            let at = |d: isize| t[(j as isize + d).rem_euclid(m as isize) as usize];
            let (y0, y1, y2, y3) = (at(-1), at(0), at(1), at(2));
            let c1 = 0.5 * (y2 - y0);
            let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
            let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
            ph = (ph + f(i) / FS).fract();
            ((c3 * u + c2) * u + c1) * u + y1
        })
        .collect()
}

/// White noise at RMS `a` (xorshift, fixed seed).
pub fn noise(a: f64, n: usize) -> Vec<f64> {
    let mut s = 0x2545_f491_4f6c_dd1du64;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            a * 3f64.sqrt() * ((s >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0)
        })
        .collect()
}
