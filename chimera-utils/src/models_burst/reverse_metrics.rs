// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{RevM, RevR};
use crate::SR;
use crate::sig::{ERFC_INV_SQRT2, box_same, hanning, welch};

// ── REVERSE's metrics, from the click ──

fn env_db(x: &[f64], w: usize) -> Vec<f64> {
    let sq: Vec<f64> = x.iter().map(|v| v * v).collect();
    let e: Vec<f64> = box_same(&sq, w)
        .into_iter()
        .map(|v| v.sqrt() + 1e-12)
        .collect();
    let m = e.iter().copied().fold(0.0, f64::max);
    e.iter().map(|v| 20.0 * (v / m).log10()).collect()
}

pub(super) fn argmax(x: &[f64]) -> usize {
    let mut b = 0;
    for (i, &v) in x.iter().enumerate() {
        if v > x[b] {
            b = i;
        }
    }
    b
}

/// Abel–Huang NED at `t` ms (20 ms Hann), as `metrics::ned`.
fn ned1(h: &[f64], t: f64) -> f64 {
    let w = (20e-3 * SR) as usize;
    let win = hanning(w);
    let c = (t * 1e-3 * SR) as i64;
    let a = (c - w as i64 / 2).max(0) as usize;
    let seg = &h[a.min(h.len())..(a + w).min(h.len())];
    let ws: f64 = win[..seg.len()].iter().sum();
    let ww: Vec<f64> = win[..seg.len()].iter().map(|v| v / ws).collect();
    let sd = ww
        .iter()
        .zip(seg)
        .map(|(w, x)| w * x * x)
        .sum::<f64>()
        .sqrt();
    if sd > 0.0 {
        ww.iter()
            .zip(seg)
            .filter(|(_, x)| x.abs() > sd)
            .map(|(w, _)| w)
            .sum::<f64>()
            / ERFC_INV_SQRT2
    } else {
        0.0
    }
}

/// `h` from the click; `whole` for the centroid (the burst to hit + 20 ms).
pub(super) fn rev_metrics(h: &[f64], rt: [Option<f64>; 7]) -> RevM {
    let hb = &h[..h.len().min((0.75 * SR) as usize)];
    let pk = hb.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    let first = |db: f64| {
        let thr = pk * 10f64.powf(db / 20.0);
        1000.0 * hb.iter().position(|v| v.abs() >= thr).unwrap_or(0) as f64 / SR
    };
    let e = env_db(hb, 240);
    let te = argmax(&e);
    let lo = te.saturating_sub(2880);
    let hi = te.saturating_sub(288).max(lo + 1);
    let top = e[lo..hi].iter().copied().fold(f64::MIN, f64::max);
    let e20 = env_db(hb, 960);
    let ramp = [0.2, 0.4, 0.6, 0.8].map(|f| e20[(te as f64 * f) as usize]);
    let fall = 1000.0 * e[te..].iter().position(|&v| v < e[te] - 20.0).unwrap_or(0) as f64 / SR;
    let ned = [0.5, 0.75, 0.9].map(|f| {
        let c = te as f64 * f / SR * 1000.0;
        (0..11).map(|i| ned1(hb, c - 5.0 + i as f64)).sum::<f64>() / 11.0
    });
    // The whole burst's centroid, from the full IR's envelope peak.
    let ef = env_db(h, 240);
    let tf = argmax(&ef);
    let x = &h[..(tf + 960).min(h.len())];
    let (f, p) = welch(x, SR, x.len().min(2048));
    let (mut num, mut den) = (0.0, 0.0);
    for (fi, pi) in f.iter().zip(&p) {
        if (60.0..=11_000.0).contains(fi) {
            num += fi * pi;
            den += pi;
        }
    }
    RevM {
        hit_ms: 1000.0 * te as f64 / SR,
        hit_db: e[te] - top,
        ramp,
        on60: first(-60.0),
        on40: first(-40.0),
        fall_ms: fall,
        ned,
        cen: num / den,
        rt,
    }
}

/// Proposed tolerances (ADR 0095).
const T_HIT_MS: f64 = 1.0;
const T_HIT_DB: f64 = 1.5;
const T_RAMP: f64 = 3.0;
const T_ON: f64 = 0.15;
const T_FALL: f64 = 5.0;
const T_NED: f64 = 0.10;

pub(super) fn rev_resid(m: &RevM, r: &RevM) -> RevR {
    RevR {
        hit_ms: m.hit_ms - r.hit_ms,
        hit_db: m.hit_db - r.hit_db,
        ramp: core::array::from_fn(|i| m.ramp[i] - r.ramp[i]),
        on: [
            m.on60 / r.on60.max(1.0) - 1.0,
            m.on40 / r.on40.max(1.0) - 1.0,
        ],
        fall: m.fall_ms - r.fall_ms,
        ned: core::array::from_fn(|i| m.ned[i] / r.ned[i] - 1.0),
        cen: m.cen / r.cen - 1.0,
        rt: core::array::from_fn(|i| match (m.rt[i + 1], r.rt[i + 1]) {
            (Some(a), Some(b)) => a / b - 1.0,
            _ => 1.0,
        }),
    }
}

fn sq(a: f64, t: f64) -> f64 {
    (a / t).powi(2)
}

pub(super) fn rev_distance(x: &RevR) -> f64 {
    2.0 * sq(x.hit_ms, T_HIT_MS)
        + 2.0 * sq(x.hit_db, T_HIT_DB)
        + x.ramp.iter().map(|r| sq(*r, T_RAMP)).sum::<f64>() / 2.0
        + x.on.iter().map(|o| sq(*o, T_ON)).sum::<f64>() / 2.0
        + sq(x.fall, T_FALL)
        + x.ned.iter().map(|n| sq(*n, T_NED)).sum::<f64>() / 3.0
        + 3.0 * x.rt.iter().map(|r| sq(*r, 0.05)).sum::<f64>() / 5.0
        + sq(x.cen, 0.05)
}

/// The failing REVERSE metrics; `rt_judged` as the Python pass count did
/// (every preset), else on the regens only (the proposal).
pub(super) fn rev_fails(x: &RevR, rt_judged: bool) -> Vec<&'static str> {
    let mut f = vec![];
    if x.hit_ms.abs() > T_HIT_MS {
        f.push("hit_ms");
    }
    if x.hit_db.abs() > T_HIT_DB {
        f.push("hit_db");
    }
    if x.ramp.iter().any(|r| r.abs() > T_RAMP) {
        f.push("ramp");
    }
    if x.on.iter().any(|o| o.abs() > T_ON) {
        f.push("onset");
    }
    if x.fall.abs() > T_FALL {
        f.push("fall");
    }
    if x.ned.iter().any(|n| n.abs() > T_NED) {
        f.push("ned");
    }
    if x.cen.abs() > 0.05 {
        f.push("cen");
    }
    if rt_judged && x.rt.iter().any(|r| r.abs() > 0.05) {
        f.push("rt");
    }
    f
}
