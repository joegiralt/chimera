// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Render, amp_at, bh, f_peak, f0_near, harmonics, mag, play, rms};
use crate::FS;
use crate::util::measure::db;
use crate::util::sig::fft;
use rustfft::num_complex::Complex64;

// ------------------------------------------------------------ responses

/// A held note's frames: (centre s, RMS, harmonic amplitudes k·f0 < fmax).
pub fn frames(x: &[f64], f0: f64, len: usize, hop: usize, fmax: f64) -> Vec<(f64, f64, Vec<f64>)> {
    let w = bh(len);
    let kmax = (fmax / f0) as usize;
    (0..)
        .map(|i| i * hop)
        .take_while(|s| s + len <= x.len())
        .map(|s| {
            let seg = &x[s..s + len];
            let h = (1..=kmax).map(|k| amp_at(seg, &w, k as f64 * f0)).collect();
            ((s + len / 2) as f64 / FS, rms(seg), h)
        })
        .collect()
}

/// The response frames: 0.25 s, harmonics under 8 kHz.
pub const FLEN: usize = 12_000;
pub const FMAX: f64 = 8_000.0;

/// FREQ, 15 Hz up in 24ths of an octave, under 18.5 kHz.
pub fn fc_grid() -> Vec<f64> {
    (0..=250)
        .map(|i| 15.0 * 2f64.powf(i as f64 / 24.0))
        .filter(|f| *f < 18_500.0)
        .collect()
}

/// RES 0 → 1 in 40ths.
pub fn res_grid() -> Vec<f64> {
    (0..=40).map(|i| i as f64 * 0.025).collect()
}

/// A model's steady response (dB, per harmonic under FMAX) at each (res,
/// fc), on `tab` (a table at `f0`, harmonic amplitudes `ain`) at peak
/// `amp`: `[res][fc][harmonic]`.
#[allow(clippy::too_many_arguments)]
pub fn response_table(
    model: Render,
    tab: &[f64],
    ain: &[f64],
    f0: f64,
    amp: f64,
    rs: &[f64],
    fcs: &[f64],
) -> Vec<Vec<Vec<f64>>> {
    let settle = (0.3 * FS) as usize;
    let x: Vec<f64> = play(tab, &|_| f0, settle + FLEN)
        .iter()
        .map(|v| v * amp)
        .collect();
    let w = bh(FLEN);
    let kmax = ((FMAX / f0) as usize).min(ain.len());
    rs.iter()
        .map(|&r| {
            fcs.iter()
                .map(|&fc| {
                    let y = model(&x, &|_| fc, &|_| r);
                    let seg = &y[settle..];
                    (1..=kmax)
                        .map(|k| db(amp_at(seg, &w, k as f64 * f0) / (ain[k - 1] * amp)))
                        .collect()
                })
                .collect()
        })
        .collect()
}

/// Shape error between measured `r` (dB) and model `h` (dB) over the
/// harmonics within 45 dB of `r`'s top, the gain free: (mean square, gain).
pub fn shape_err(r: &[f64], h: &[f64]) -> (f64, f64) {
    let top = r
        .iter()
        .filter(|v| v.is_finite())
        .fold(f64::MIN, |m, v| m.max(*v));
    let use_k: Vec<usize> = (0..r.len().min(h.len()))
        .filter(|&i| r[i].is_finite() && r[i] > top - 45.0)
        .collect();
    let n = use_k.len().max(1) as f64;
    let g = use_k.iter().map(|&i| r[i] - h[i]).sum::<f64>() / n;
    let e = use_k
        .iter()
        .map(|&i| (r[i] - h[i] - g).powi(2))
        .sum::<f64>()
        / n;
    (e, g)
}

/// The best fc (index into the row) for one frame: (index, error, gain).
pub fn best_fc(r: &[f64], row: &[Vec<f64>]) -> (usize, f64, f64) {
    let mut best = (0, f64::MAX, 0.0);
    for (j, h) in row.iter().enumerate() {
        let (e, g) = shape_err(r, h);
        if e < best.1 {
            best = (j, e, g);
        }
    }
    best
}

/// Per frame of a response track: the peak above H1 (dB), the peak's
/// frequency, its −3 dB width over its frequency, and H1 itself (dB).
#[derive(Clone, Copy, Debug, Default)]
pub struct Shape {
    pub peak: f64,
    pub fpk: f64,
    pub width: f64,
    pub h1: f64,
}

/// `h` re `aref` in dB, NaN where the take is at its floor (−100 dBFS) or
/// the reference wave has a notch (10 dB under a saw's 1/k).
pub fn masked(h: &[f64], aref: &[f64]) -> Vec<f64> {
    h.iter()
        .zip(aref)
        .enumerate()
        .map(|(i, (a, b))| {
            if *a < 1e-5 || db(b * (i + 1) as f64 / aref[0]) < -10.0 {
                f64::NAN
            } else {
                db(a / b)
            }
        })
        .collect()
}

/// A response's `Shape`, after a 3-harmonic median (one noisy partial is
/// not a peak).
pub fn shape_of(r: &[f64], f0: f64) -> Shape {
    let r: Vec<f64> = (0..r.len())
        .map(|i| {
            let mut w: Vec<f64> = r[i.saturating_sub(1)..(i + 2).min(r.len())]
                .iter()
                .copied()
                .filter(|v| v.is_finite())
                .collect();
            if w.is_empty() || !r[i].is_finite() {
                return f64::NAN;
            }
            w.sort_by(f64::total_cmp);
            w[w.len() / 2]
        })
        .collect();
    let Some((i, &pk)) = r
        .iter()
        .enumerate()
        .filter(|v| v.1.is_finite())
        .max_by(|a, b| a.1.total_cmp(b.1))
    else {
        return Shape::default();
    };
    let ok = |j: usize| !r[j].is_finite() || r[j] > pk - 3.0;
    let mut lo = i;
    while lo > 0 && ok(lo - 1) {
        lo -= 1;
    }
    let mut hi = i;
    while hi + 1 < r.len() && ok(hi + 1) {
        hi += 1;
    }
    Shape {
        peak: pk - r[0],
        fpk: (i + 1) as f64 * f0,
        width: (hi - lo + 1) as f64 / (i + 1) as f64,
        h1: r[0],
    }
}

/// `v` over `t`, interpolated in log at `at` (held past the ends).
pub fn interp_log(t: &[f64], v: &[f64], at: f64) -> f64 {
    if at <= t[0] {
        return v[0];
    }
    for i in 1..t.len() {
        if at <= t[i] {
            let u = (at - t[i - 1]) / (t[i] - t[i - 1]);
            return (v[i - 1].ln() * (1.0 - u) + v[i].ln() * u).exp();
        }
    }
    v[v.len() - 1]
}

/// A gate following a take's level (on above −65 dBFS RMS in 10 ms), 5 ms
/// ramps.
pub fn gate_of(x: &[f64]) -> Vec<f64> {
    let w = 480;
    let on: Vec<bool> = x
        .chunks(w)
        .map(|c| rms(c) > 10f64.powf(-65.0 / 20.0))
        .collect();
    let mut g = 0.0f64;
    let step = 1.0 / 240.0;
    (0..x.len())
        .map(|i| {
            let t = if on[i / w] { 1.0 } else { 0.0 };
            g += (t - g).clamp(-step, step);
            g
        })
        .collect()
}

/// A held take's f0, read over its 50–85 % stretch.
pub fn take_f0(x: &[f64]) -> f64 {
    let n = x.len();
    f0_near(&x[n / 2..n * 85 / 100], 56.4, 4)
}

/// The ideal linear 4-pole (four equal poles at `fc`, loop gain `k`, a
/// share `c` of the input added to the feedback): |H| in dB at `f`.
pub fn lin4(f: f64, fc: f64, k: f64, c: f64) -> f64 {
    let s = Complex64::new(0.0, f / fc);
    let one = Complex64::new(1.0, 0.0);
    let g = one / (one + s).powi(4);
    db(((1.0 + c * k) * g / (1.0 + k * g)).norm())
}

/// `kobol comp`'s fit: the linear 4-pole at loop gain `k` and input share
/// `c` against masked response frames `rk` (dB re the open plateau, at
/// f0 `f0`; the model re itself at `open` Hz), each frame's FREQ free on
/// `fcs`: (mean square error, the FREQs).
pub fn fit_lin4(
    rk: &[Vec<f64>],
    f0: f64,
    open: f64,
    fcs: &[f64],
    k: f64,
    c: f64,
) -> (f64, Vec<f64>) {
    let mut tot = 0.0;
    let mut fcv = Vec::new();
    for r in rk {
        let (mut be, mut bf) = (f64::MAX, 0.0);
        let top = r
            .iter()
            .filter(|v| v.is_finite())
            .fold(f64::MIN, |m, v| m.max(*v));
        for &fc in fcs {
            let (mut e, mut n) = (0.0, 0.0);
            for (i, &v) in r.iter().enumerate() {
                if v.is_finite() && v > top - 45.0 {
                    let f = (i + 1) as f64 * f0;
                    let m = lin4(f, fc, k, c) - lin4(f, open, 0.0, 0.0);
                    e += (v - m).powi(2);
                    n += 1.0;
                }
            }
            if e / n < be {
                (be, bf) = (e / n, fc);
            }
        }
        tot += be;
        fcv.push(bf);
    }
    (tot / rk.len() as f64, fcv)
}

/// Steps of each harmonic re the quietest take, H1's step taken out: the
/// shape change with level. (H1 step, peak-band change, top-band change,
/// worst |change|, every harmonic's change), over harmonics within 50 dB
/// of the strongest.
pub fn steps(q: &[f64], x: &[f64]) -> (f64, f64, f64, f64, Vec<f64>) {
    let top = q.iter().fold(0.0f64, |m, v| m.max(*v));
    let d1 = db(x[0] / q[0]);
    let d: Vec<f64> = q
        .iter()
        .zip(x)
        .map(|(a, b)| {
            if *a > top * 10f64.powf(-50.0 / 20.0) {
                db(b / a) - d1
            } else {
                f64::NAN
            }
        })
        .collect();
    let pk = (0..q.len())
        .max_by(|&i, &j| q[i].total_cmp(&q[j]))
        .unwrap_or(0);
    let band = |lo: usize, hi: usize| {
        let v: Vec<f64> = d[lo.min(d.len())..hi.min(d.len())]
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .collect();
        v.iter().sum::<f64>() / v.len().max(1) as f64
    };
    let worst = d
        .iter()
        .filter(|v| v.is_finite())
        .fold(0.0f64, |m, v| m.max(v.abs()));
    (
        d1,
        band(pk.saturating_sub(1), pk + 2),
        band(pk * 3, pk * 4),
        worst,
        d,
    )
}

/// A self-oscillation note: (start s, end s, Hz, peak dBFS, H2 dBc, H3 dBc).
pub type Note = (f64, f64, f64, f64, f64, f64);

/// The self-oscillating notes of `x`: runs of 0.2 s frames whose loudest
/// partial holds within 1 %, measured on their inner frames.
pub fn osc_notes(x: &[f64]) -> Vec<Note> {
    let len = 9600;
    let fr: Vec<(f64, f64, f64)> = x
        .chunks(len)
        .enumerate()
        .map(|(i, c)| {
            if c.len() < len || rms(c) < 1e-3 {
                return (i as f64 * 0.2, 0.0, 0.0);
            }
            let (f, a) = f_peak(c);
            (i as f64 * 0.2, f, a)
        })
        .collect();
    let mut notes = Vec::new();
    let mut i = 0;
    while i < fr.len() {
        if fr[i].1 == 0.0 {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < fr.len() && fr[j + 1].1 > 0.0 && (fr[j + 1].1 / fr[i].1 - 1.0).abs() < 0.01 {
            j += 1;
        }
        // Inner frames only: the edges hold the step.
        if j >= i + 2 {
            let s0 = ((fr[i].0 + 0.2) * FS) as usize;
            let s1 = (fr[j].0 * FS) as usize;
            let segx = &x[s0..s1];
            let f = f0_near(segx, fr[i + 1].1, 1);
            let h = harmonics(segx, f, 3);
            let pk = segx.iter().fold(0.0f64, |m, v| m.max(v.abs()));
            notes.push((
                fr[i].0,
                fr[j].0 + 0.2,
                f,
                db(pk),
                db(h[1] / h[0]),
                db(h[2] / h[0]),
            ));
        }
        i = j + 1;
    }
    notes
}

/// Notes' summary: (count, peak-level spread dB, mean H2, mean H3 dBc).
pub fn osc_summary(n: &[Note]) -> (usize, f64, f64, f64) {
    let pk: Vec<f64> = n.iter().map(|m| m.3).collect();
    let spread =
        pk.iter().fold(f64::MIN, |m, v| m.max(*v)) - pk.iter().fold(f64::MAX, |m, v| m.min(*v));
    let l = n.len().max(1) as f64;
    (
        n.len(),
        spread,
        n.iter().map(|m| m.4).sum::<f64>() / l,
        n.iter().map(|m| m.5).sum::<f64>() / l,
    )
}

/// The ring at `RES max`, the VCO playing: the loudest partial 0.8–1.3
/// kHz more than 8 Hz off any harmonic of `f0`, re H1 (dB): `kobol
/// squelch`'s measure, on `y` (FREQ 1010 Hz, off every harmonic).
pub fn ring_over(y: &[f64], f0: f64) -> f64 {
    let w = bh(y.len());
    let h1 = amp_at(y, &w, f0);
    let n = (y.len() * 4).next_power_of_two();
    let m = mag(y, n);
    let df = FS / n as f64;
    let (lo, hi) = ((800.0 / df) as usize, (1300.0 / df) as usize);
    let best = m[lo..hi]
        .iter()
        .enumerate()
        .filter(|(j, _)| {
            let f = (lo + j) as f64 * df;
            (f / f0 - (f / f0).round()).abs() * f0 > 8.0
        })
        .fold(0.0f64, |a, (_, v)| a.max(*v));
    db(best / h1)
}

/// Level (dB) and spectral centroid (log2 Hz, 60 Hz–16 kHz) every 10 ms,
/// 2048-sample frames.
pub fn ltrack(x: &[f64]) -> Vec<(f64, f64)> {
    let n = 2048;
    let hop = 480;
    let w = bh(n);
    (0..)
        .map(|i| i * hop)
        .take_while(|s| s + n <= x.len())
        .map(|s| {
            let b: Vec<f64> = x[s..s + n].iter().zip(&w).map(|(a, b)| a * b).collect();
            let m = fft(&b);
            let (mut a, mut e) = (0.0, 0.0);
            for (i, v) in m[..n / 2].iter().enumerate() {
                let f = i as f64 * FS / n as f64;
                if (60.0..16_000.0).contains(&f) {
                    let pw = v.norm_sqr();
                    a += pw * f.log2();
                    e += pw;
                }
            }
            (
                10.0 * e.max(1e-30).log10(),
                if e > 0.0 { a / e } else { 0.0 },
            )
        })
        .collect()
}

/// The centroid error of track `o` against `k` (octaves rms), over `k`'s
/// frames within 40 dB of its top.
pub fn centroid_err(k: &[(f64, f64)], o: &[(f64, f64)]) -> f64 {
    let top = k.iter().fold(f64::MIN, |m, v| m.max(v.0));
    let idx: Vec<usize> = (0..k.len().min(o.len()))
        .filter(|&i| k[i].0 > top - 40.0)
        .collect();
    (idx.iter().map(|&i| (k[i].1 - o[i].1).powi(2)).sum::<f64>() / idx.len().max(1) as f64).sqrt()
}

/// The phrase fit's score: level (gain free, in 6 dB units) and centroid
/// (octaves), mean square, over `k`'s frames within 40 dB of its top.
pub fn phrase_err(k: &[(f64, f64)], o: &[(f64, f64)]) -> f64 {
    let top = k.iter().fold(f64::MIN, |m, v| m.max(v.0));
    let idx: Vec<usize> = (0..k.len().min(o.len()))
        .filter(|&i| k[i].0 > top - 40.0)
        .collect();
    let g = idx.iter().map(|&i| k[i].0 - o[i].0).sum::<f64>() / idx.len() as f64;
    idx.iter()
        .map(|&i| ((k[i].0 - o[i].0 - g) / 6.0).powi(2) + (k[i].1 - o[i].1).powi(2))
        .sum::<f64>()
        / idx.len() as f64
}

/// Harmonic shape distance (dB rms over harmonics within 50 dB of each
/// frame's strongest, below 8 kHz), 0.25 s frames, gain-free per frame:
/// how alike the spectra of `b` and `a` are, not their level.
pub fn shape_lsd(a: &[f64], b: &[f64], f0: f64) -> f64 {
    let len = 12_000;
    let kmax = (8_000.0 / f0) as usize;
    let mut tot = Vec::new();
    for s in (len..a.len().min(b.len()).saturating_sub(len)).step_by(len) {
        if rms(&a[s..s + len]) < 1e-4 {
            continue;
        }
        let (ha, hb) = (
            harmonics(&a[s..s + len], f0, kmax),
            harmonics(&b[s..s + len], f0, kmax),
        );
        let top = ha.iter().fold(0.0f64, |m, v| m.max(*v));
        let d: Vec<f64> = ha
            .iter()
            .zip(&hb)
            .filter(|(x, _)| **x > top * 10f64.powf(-2.5))
            .map(|(x, y)| db(*y) - db(*x))
            .collect();
        let g = d.iter().sum::<f64>() / d.len().max(1) as f64;
        tot.push((d.iter().map(|v| (v - g).powi(2)).sum::<f64>() / d.len().max(1) as f64).sqrt());
    }
    tot.iter().sum::<f64>() / tot.len().max(1) as f64
}

/// RMS over the louder half of 0.1 s frames: the A/B's level match.
pub fn loud_rms(x: &[f64]) -> f64 {
    let mut e: Vec<f64> = x.chunks(4800).map(rms).collect();
    e.sort_by(|a, b| b.total_cmp(a));
    let h = &e[..(e.len() / 2).max(1)];
    (h.iter().map(|v| v * v).sum::<f64>() / h.len() as f64).sqrt()
}
