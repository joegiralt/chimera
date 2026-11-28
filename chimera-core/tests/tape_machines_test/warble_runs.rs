// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// `blocks` of a voice's WARBLE at TAPE 1, cents.
fn warble(seed: u32, blocks: usize) -> Vec<f32> {
    let mut w = Warble::new();
    w.seed(seed);
    (0..blocks).map(|_| w.cents(1.0, 750.0)).collect()
}

#[test]
fn warble_bounds() {
    let d = warble(1, 8 * 750);
    let peak = d.iter().fold(0.0f32, |m, c| m.max(c.abs()));
    assert!((20.0..=33.0).contains(&peak), "{peak}");
    // A glide: a block moves at most 1/(0.2 s · 750) of the way to a
    // target at most 66 cents off.
    let most = 66.0 / (0.2 * 750.0);
    let step = d.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
    assert!(step <= most + 1e-4, "{step} a block");
    assert!(step > 0.3 * most, "it moves: {step}");
    // TAPE scales it.
    let mut w = Warble::new();
    w.seed(1);
    let half: Vec<f32> = (0..100).map(|_| w.cents(0.5, 750.0)).collect();
    for (a, b) in half.iter().zip(&d) {
        assert!((a - 0.5 * b).abs() < 1e-5);
    }
}

fn correlation(a: &[f32], b: &[f32]) -> f64 {
    let n = a.len().min(b.len()) as f64;
    let (ma, mb) = (
        a.iter().map(|&x| x as f64).sum::<f64>() / n,
        b.iter().map(|&x| x as f64).sum::<f64>() / n,
    );
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (&x, &y) in a.iter().zip(b) {
        let (x, y) = (x as f64 - ma, y as f64 - mb);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    ab / (aa * bb).sqrt()
}

#[test]
fn warble_is_not_periodic() {
    let d = warble(3, 120 * 750);
    let ac = |lag: usize| correlation(&d[..d.len() - lag], &d[lag..]);
    // The capstan's wow repeats every 2 s; the warble has no line: past
    // its glide, no lag correlates.
    let lags: Vec<(usize, f64)> = (150..=3_000).step_by(15).map(|l| (l, ac(l))).collect();
    for w in lags.windows(3) {
        let (l, c) = w[1];
        if c > w[0].1 && c > w[2].1 {
            assert!(c <= 0.5, "a peak of {c} at {} s", l as f64 / 750.0);
        }
    }
    assert!(ac(1_500) < 0.5, "{}", ac(1_500));
}

#[test]
fn warble_voices_differ() {
    let r = correlation(&warble(1, 8 * 750), &warble(2, 8 * 750));
    assert!(r.abs() < 0.5, "{r}");
}
