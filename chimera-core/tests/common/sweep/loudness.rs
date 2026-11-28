// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Whether the peak is within the output stage's ceiling.
pub fn within_ceiling(peak: f32) -> bool {
    peak <= CEILING * (1.0 + 1e-6)
}

pub fn db(x: f32) -> f32 {
    20.0 * (x.max(1e-12)).log10()
}

/// Ungated BS.1770 loudness of an interleaved stereo run at 48 kHz: the
/// K-weighting's shelf and high-pass, then −0.691 + 10·log10 of the sides'
/// mean squares summed. Over a sustained window it is the integrated
/// loudness less the gate, which a held note never trips.
pub fn lufs(x: &[f32]) -> f32 {
    let ms = |s: Vec<f64>| s.iter().map(|v| v * v).sum::<f64>() / s.len().max(1) as f64;
    let (l, r) = k_weighted(x);
    (-0.691 + 10.0 * (ms(l) + ms(r)).max(1e-20).log10()) as f32
}

/// Each side of an interleaved stereo run, K-weighted (BS.1770's shelf
/// and high-pass at 48 kHz).
fn k_weighted(x: &[f32]) -> (Vec<f64>, Vec<f64>) {
    let biquad = |b: [f64; 3], a: [f64; 2], s: &[f64]| -> Vec<f64> {
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        s.iter()
            .map(|&x0| {
                let y = b[0] * x0 + b[1] * x1 + b[2] * x2 - a[0] * y1 - a[1] * y2;
                (x2, x1, y2, y1) = (x1, x0, y1, y);
                y
            })
            .collect()
    };
    let k = |s: Vec<f64>| {
        let s = biquad(
            [
                1.535_124_859_586_97,
                -2.691_696_189_406_38,
                1.198_392_810_852_85,
            ],
            [-1.690_659_293_182_41, 0.732_480_774_215_85],
            &s,
        );
        biquad(
            [1.0, -2.0, 1.0],
            [-1.990_047_454_833_98, 0.990_072_250_366_21],
            &s,
        )
    };
    (
        k(x.iter().step_by(2).map(|&v| v as f64).collect()),
        k(x.iter().skip(1).step_by(2).map(|&v| v as f64).collect()),
    )
}

/// BS.1770-4 integrated loudness of an interleaved stereo run at 48 kHz:
/// 400 ms blocks at 75 % overlap, gated at −70 LUFS, then at 10 LU under
/// the mean of what passed: a phrase's gaps and tails don't dilute it.
pub fn lufs_gated(x: &[f32]) -> f32 {
    let (l, r) = k_weighted(x);
    let (n, hop) = (19_200, 4_800);
    let z: Vec<f64> = (0..l.len().saturating_sub(n) / hop + 1)
        .map(|i| {
            let w = i * hop..(i * hop + n).min(l.len());
            let len = w.len().max(1) as f64;
            (l[w.clone()].iter().map(|v| v * v).sum::<f64>()
                + r[w].iter().map(|v| v * v).sum::<f64>())
                / len
        })
        .collect();
    let loud = |m: f64| -0.691 + 10.0 * m.max(1e-20).log10();
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    let abs: Vec<f64> = z.iter().copied().filter(|&m| loud(m) > -70.0).collect();
    let gate = loud(mean(&abs)) - 10.0;
    let rel: Vec<f64> = abs.into_iter().filter(|&m| loud(m) > gate).collect();
    loud(mean(&rel)) as f32
}
