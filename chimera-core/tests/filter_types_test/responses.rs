// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn clean_labels_name_what_they_do() {
    let k = FilterKind::Svf;
    assert_eq!(
        k.mode_labels(),
        ["LP1", "LP2", "LP4", "BP2", "BP4", "HP4", "NOTCH1", "NOTCH2"]
    );
    for (&m, &l) in k.modes().iter().zip(k.mode_labels()) {
        assert_eq!(k.mode_label(m), l);
    }
    assert_eq!(k.mode_label(FilterMode::Lp6), "LP1");
    assert_eq!(k.mode_label(FilterMode::Notch), "NOTCH1");
    assert_eq!(k.mode_label(FilterMode::Phaser), "NOTCH2");
    // Labels only: the disk keeps its idents.
    assert_eq!(FilterMode::Lp6.disk_ident(), "LP6");
    assert_eq!(FilterMode::Notch.disk_ident(), "NOTCH");
    assert_eq!(FilterMode::Phaser.disk_ident(), "PHASER");
}

/// `mode`'s gain at `f`, dB, at a held `fc` and RES: a unit sine, read over
/// 2 s after 0.25 s (a whole number of periods at any half-hertz `f`).
fn gain_db(mode: FilterMode, fc: f32, res: f32, f: f32) -> f32 {
    let (settle, n) = ((0.25 * FS) as usize, (2.0 * FS) as usize);
    let w = core::f64::consts::TAU * f64::from(f) / f64::from(FS);
    let y = render(mode, fc, res, settle + n, |i| (w * i as f64).sin() as f32);
    mag_db(&y[settle..], f, FS)
}

/// The digital frequency of the analog prototype's `w` × FREQ: CLEAN's `g`
/// prewarps FREQ, so `tan(π f/fs) = w·g`.
fn proto_hz(fc: f32, w: f32) -> f32 {
    FS / core::f32::consts::PI * (w * g_of(fc, FS)).atan()
}

/// RES 0 (spec § Modes against the Cascadia). Slopes are read over 4..8 ×
/// FREQ on the prototype's axis: over 2..4 × the cascade's second stage
/// (`k₂` = 2.7) is not yet at its asymptote, and LP4 reads −20.1 dB/oct.
#[test]
fn clean_responses_match_the_prototype() {
    for fc in [250.0f32, 1000.0, 4000.0] {
        let g = |mode, f| gain_db(mode, fc, 0.0, f);
        for (mode, want, tol) in [
            (FilterMode::Lp6, -6.0, 1.5),
            (FilterMode::Lp12, -12.0, 2.0),
            (FilterMode::Lp24, -24.0, 3.0),
        ] {
            let slope = g(mode, proto_hz(fc, 8.0)) - g(mode, proto_hz(fc, 4.0));
            println!("{fc} Hz {mode:?}: {slope:.2} dB/oct");
            assert!((slope - want).abs() <= tol, "{fc} Hz {mode:?}: {slope:.2}");
        }
        // HP4 the mirror image, over 1/8..1/4 × FREQ.
        let hp = g(FilterMode::Hp24, proto_hz(fc, 0.25)) - g(FilterMode::Hp24, proto_hz(fc, 0.125));
        println!("{fc} Hz HP24: {hp:.2} dB/oct");
        assert!((hp - 24.0).abs() <= 3.0, "{fc} Hz HP24: {hp:.2}");
        // LP1 crosses −3 dB within FREQ ± 3 %.
        let cut = -3.0103;
        let (lo, hi) = (g(FilterMode::Lp6, fc * 0.97), g(FilterMode::Lp6, fc * 1.03));
        assert!(lo > cut && hi < cut, "{fc} Hz LP1: {lo:.3}, {hi:.3}");
        // BP2 and BP4 peak within FREQ ± 3 %.
        for mode in [FilterMode::Bp12, FilterMode::Bp24] {
            let (lo, at, hi) = (g(mode, fc * 0.97), g(mode, fc), g(mode, fc * 1.03));
            assert!(at > lo && at > hi, "{fc} Hz {mode:?}: {lo}, {at}, {hi}");
        }
        // NOTCH1: its zero at 2 × FREQ (digitally `tan(π f/fs) = 2g`),
        // found within ± 3 % and ≥ 30 dB deep against DC's 0 dB.
        let fz = proto_hz(fc, 2.0);
        let sweep: Vec<(f32, f32)> = (-5..=5)
            .map(|i| {
                let f = fz * (1.0 + 0.01 * i as f32);
                (f, g(FilterMode::Notch, f))
            })
            .collect();
        let (f_min, _) = sweep
            .iter()
            .copied()
            .fold((0.0, f32::INFINITY), |m, x| if x.1 < m.1 { x } else { m });
        let depth = g(FilterMode::Notch, fz);
        println!("{fc} Hz NOTCH1: zero {fz:.1} Hz, {depth:.1} dB; min at {f_min:.1}");
        assert!(
            (f_min / fz - 1.0).abs() <= 0.03,
            "{fc} Hz NOTCH1: min at {f_min}"
        );
        assert!(depth <= -30.0, "{fc} Hz NOTCH1: {depth:.1} dB at the zero");
        // FREQ itself an 8.6 dB dip at Q 0.
        let at = g(FilterMode::Notch, fc);
        assert!((at + 8.6).abs() <= 0.5, "{fc} Hz NOTCH1 at FREQ: {at:.2}");
    }
}

/// LP1 is `lp + bp`: the one-pole at Q 0, and Q peaks it at FREQ by `√2/k`.
#[test]
fn lp1_at_q0_is_the_one_pole_and_q_peaks_it() {
    let fc = 1000.0;
    let at0 = gain_db(FilterMode::Lp6, fc, 0.0, fc);
    assert!((at0 + 3.01).abs() <= 0.2, "RES 0: {at0:.3} dB");
    let k = clean_k(0.5);
    let want = 20.0 * (2f32.sqrt() / k).log10();
    let at = gain_db(FilterMode::Lp6, fc, 0.5, fc);
    assert!(
        (at - want).abs() <= 0.5,
        "RES 0.5: {at:.2} dB, want {want:.2}"
    );
}

/// Broadband loudness, dB: the level of pink noise through a power
/// response, the mean of `|H|²` over log frequency, 20 Hz – 20 kHz. White
/// noise's would weight the top octave as all the others together, where
/// the feedback's one-sample delay sets the level, not the notches.
fn pink_db(p: &[f64]) -> f64 {
    let n = 2000;
    let mean = (0..n)
        .map(|i| {
            let f = 20.0 * 1000f64.powf(i as f64 / (n - 1) as f64);
            p[(f * WELCH_N as f64 / f64::from(FS)).round() as usize]
        })
        .sum::<f64>()
        / n as f64;
    10.0 * mean.log10()
}

/// NOTCH2's segment length: a 2^15-point Welch average.
const WELCH_N: usize = 1 << 15;

/// White noise, ±1: sample `i` is splitmix64(i)'s top 24 bits. (The bound
/// grid's hash noise is 7 dB from flat across the band.)
fn white(i: usize) -> f32 {
    let mut z = (i as u64)
        .wrapping_add(1)
        .wrapping_mul(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ (z >> 31)) >> 40) as f32 / (1u32 << 23) as f32 - 1.0
}

/// NOTCH2's power response `|H|²` per bin (`k·fs/WELCH_N`, 0..=N/2) at
/// FREQ `fc` and RES `res`: white noise in, the H1 estimate `|Pxy|/Pxx` of
/// a Welch average (Hann, half overlap, 8 segments) after 0.1 s.
fn notch2_power(fc: f32, res: f32) -> Vec<f64> {
    let (settle, segs) = ((0.1 * FS) as usize, 8);
    let n = settle + WELCH_N / 2 * (segs + 1);
    let noise = white;
    let y = render(FilterMode::Phaser, fc, res, n, noise);
    let hann = |i: usize| 0.5 - 0.5 * (core::f64::consts::TAU * i as f64 / WELCH_N as f64).cos();
    let bins = WELCH_N / 2 + 1;
    let (mut pxx, mut pxy) = (vec![0.0f64; bins], vec![(0.0f64, 0.0f64); bins]);
    for s in 0..segs {
        let at = settle + s * WELCH_N / 2;
        let spec = |f: &dyn Fn(usize) -> f64| {
            let mut re: Vec<f64> = (0..WELCH_N).map(|i| f(at + i) * hann(i)).collect();
            let mut im = vec![0.0; WELCH_N];
            fft(&mut re, &mut im);
            (re, im)
        };
        let (xr, xi) = spec(&|i| f64::from(noise(i)));
        let (yr, yi) = spec(&|i| f64::from(y[i]));
        for k in 0..bins {
            pxx[k] += xr[k] * xr[k] + xi[k] * xi[k];
            // conj(X)·Y
            pxy[k].0 += xr[k] * yr[k] + xi[k] * yi[k];
            pxy[k].1 += xr[k] * yi[k] - xi[k] * yr[k];
        }
    }
    (0..bins)
        .map(|k| (pxy[k].0 * pxy[k].0 + pxy[k].1 * pxy[k].1) / (pxx[k] * pxx[k]))
        .collect()
}

fn bin_hz(k: f64) -> f64 {
    k * f64::from(FS) / WELCH_N as f64
}

/// The bin's vertex: a parabola through `p[m − 1..=m + 1]`, in bins.
fn vertex(p: &[f64], m: usize) -> f64 {
    let (a, b, c) = (p[m - 1], p[m], p[m + 1]);
    m as f64 + 0.5 * (a - c) / (a - 2.0 * b + c)
}

/// The minima ≥ 25 dB under the response's median (10 Hz – 22 kHz), Hz:
/// one per run of bins below that, each at its parabola's vertex on `|H|²`,
/// which is quadratic about an exact zero.
fn notch2_notches(p: &[f64]) -> Vec<f64> {
    let span = (10.0 * WELCH_N as f32 / FS) as usize..(22_000.0 * WELCH_N as f32 / FS) as usize;
    let mut db: Vec<f64> = p[span.clone()].iter().map(|v| 10.0 * v.log10()).collect();
    db.sort_by(f64::total_cmp);
    let floor = db[db.len() / 2] - 25.0;
    let deep = |k: usize| 10.0 * p[k].log10() < floor;
    let mut found = Vec::new();
    let mut k = span.start;
    while k < span.end {
        if !deep(k) {
            k += 1;
            continue;
        }
        let start = k;
        while k < span.end && deep(k) {
            k += 1;
        }
        let m = (start..k).min_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap();
        found.push(bin_hz(vertex(p, m)));
    }
    found
}

/// The response's peak between the two notches, Hz: the vertex of a
/// parabola on dB.
fn notch2_peak(p: &[f64]) -> f64 {
    let n = notch2_notches(p);
    assert_eq!(n.len(), 2, "{n:?}");
    let (lo, hi) = (
        (n[0] * WELCH_N as f64 / f64::from(FS)) as usize + 2,
        (n[1] * WELCH_N as f64 / f64::from(FS)) as usize - 1,
    );
    let m = (lo..hi).max_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap();
    let db: Vec<f64> = p[m - 1..=m + 1].iter().map(|v| 10.0 * v.log10()).collect();
    bin_hz(m as f64 + vertex(&db, 1) - 1.0)
}

/// The digital notches at FREQ `fc`: `(fs/π)·atan(g·tan(π/8))` and
/// `(fs/π)·atan(g·tan(3π/8))`, the analog 0.414 × and 2.414 × FREQ.
fn notch2_want(fc: f32) -> [f64; 2] {
    let g = f64::from(g_of(fc, FS));
    let pi = core::f64::consts::PI;
    [pi / 8.0, 3.0 * pi / 8.0].map(|a| f64::from(FS) / pi * (g * a.tan()).atan())
}

/// Two exact notches at every Q (spec § CLEAN's DSP, test 6): the output is
/// `(1 + A)·u`, zero where the four all-passes turn −180° and −540°.
#[test]
fn notch2_has_two_exact_notches_that_sweep_in_octaves() {
    for res in [0.0f32, 0.5, 1.0] {
        let mut last: Option<[f64; 2]> = None;
        for fc in [200.0f32, 400.0, 800.0, 1600.0] {
            let got = notch2_notches(&notch2_power(fc, res));
            let want = notch2_want(fc);
            println!("NOTCH2 {fc} Hz Q {res}: notches {got:.2?}, want {want:.2?}");
            assert_eq!(got.len(), 2, "{fc} Hz Q {res}: {got:?}");
            for (g, w) in got.iter().zip(want) {
                assert!((g / w - 1.0).abs() <= 0.03, "{fc} Hz Q {res}: {g} vs {w}");
            }
            if let Some(l) = last {
                for (g, l) in got.iter().zip(l) {
                    let oct = (g / l).log2();
                    assert!((oct - 1.0).abs() <= 0.05, "{fc} Hz Q {res}: {oct:.3} oct");
                }
            }
            last = Some([got[0], got[1]]);
        }
    }
}

/// The `√(1 − fb)` law's ceiling on the peak's rise: `10·log10(1/0.3)` =
/// 5.229 dB at `fb` 0.7, which the spec rounds to 5.2.
const NOTCH2_RISE_DB: f32 = 5.23;

/// Q is feedback, `fb = 0.7·RES`, scaled by `√(1 − fb)`: the peak between
/// the notches rises with Q, but the loudness (`pink_db`) holds to 2 kHz.
#[test]
fn notch2_q_raises_the_peaks_but_not_the_loudness() {
    for fc in [200.0f32, 400.0, 800.0, 1600.0, 2000.0, 8000.0] {
        // Found on the Welch spectrum, read by a sine at the nearest half
        // hertz: the peak is broad, and the bound is within 1e-3 dB of it.
        let peaks: Vec<f32> = [0.0f32, 0.5, 1.0]
            .iter()
            .map(|&res| {
                let hz = (notch2_peak(&notch2_power(fc, res)) * 2.0).round() / 2.0;
                gain_db(FilterMode::Phaser, fc, res, hz as f32)
            })
            .collect();
        println!("NOTCH2 {fc} Hz peak at Q 0, 0.5, 1: {peaks:.4?} dB");
        assert!(
            peaks[0] < peaks[1] && peaks[1] < peaks[2],
            "{fc} Hz: {peaks:?}"
        );
        let rise = peaks[2] - peaks[0];
        assert!(rise <= NOTCH2_RISE_DB, "{fc} Hz: +{rise:.4} dB");
    }
    for fc in [200.0f32, 400.0, 800.0, 1600.0, 2000.0] {
        let level = |res: f32| pink_db(&notch2_power(fc, res));
        let at0 = level(0.0);
        let levels: Vec<f64> = (0..=4).map(|q| level(q as f32 / 4.0) - at0).collect();
        println!("NOTCH2 {fc} Hz pink level re Q 0, Q 0..1: {levels:.2?} dB");
        for (q, l) in levels.iter().enumerate() {
            assert!(l.abs() <= 1.5, "{fc} Hz Q {}: {l:+.2} dB", q as f32 / 4.0);
        }
    }
}

/// NOTCH2 never self-oscillates (as the Cascadia's PHZR): at RES 1
/// an impulse dies 80 dB within 0.5 s at every FREQ of the bound grid. A
/// loop that runs away overflows, and the NaN reset would silence it, so
/// every sample is held finite and the peak to the impulse's own 1. RES 1.5
/// and −3, which no knob reaches but a route or tap past the clamp could,
/// hold `fb` to ±0.7 as well.
#[test]
fn notch2_never_self_oscillates() {
    let mut worst = f32::NEG_INFINITY;
    for fi in 0..24 {
        for res in [1.0, 1.5, -3.0] {
            let fc = 20.0 * 1000f32.powf(fi as f32 / 23.0);
            worst = worst.max(notch2_impulse_decay(fc, res));
        }
    }
    println!("NOTCH2 RES 1, 1.5, −3: the impulse's level after 0.5 s, at worst {worst:.1} dB");
}

/// NOTCH2's impulse at `fc` and `res`: finite, bounded, and
/// 80 dB down after 0.5 s; that level, dB.
fn notch2_impulse_decay(fc: f32, res: f32) -> f32 {
    let y = render(FilterMode::Phaser, fc, res, (0.6 * FS) as usize, impulse);
    assert!(y.iter().all(|v| v.is_finite()), "{fc} Hz");
    let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    // `|1 + A| ≤ 2` times the trim `½√(1 − fb)`: 1 at fb ≥ 0, √1.7 at −0.7.
    let most = if res >= 0.0 { 1.0 } else { 1.7f32.sqrt() };
    assert!(peak <= most, "{fc} Hz RES {res}: peak {peak}");
    let late = y[(0.5 * FS) as usize..]
        .iter()
        .fold(0.0f32, |m, v| m.max(v.abs()));
    let db = 20.0 * (late / peak).log10();
    assert!(db < -80.0, "{fc} Hz RES {res}: {db:.1} dB after 0.5 s");
    db
}

/// NOTCH2's tail counts as ringing (`rings`), so a voice ending on it fades
/// rather than cuts: an impulse at 20 Hz, RES 1, still rings 0.25 s on,
/// held only in the all-passes and the feedback; `reset` silences it.
#[test]
fn notch2_rings_until_reset() {
    let mut p = FilterParams::default();
    assert!(p.set_mode(FilterMode::Phaser));
    (p.cutoff, p.resonance) = (20.0, 1.0);
    let mut f = Clean::new();
    for b in 0..(0.25 * FS) as usize / BLOCK_SIZE {
        let mut buf: [f32; BLOCK_SIZE] = core::array::from_fn(|i| impulse(b * BLOCK_SIZE + i));
        f.process(&mut buf, &p, SR, &FilterMods::NONE);
    }
    let s = f.states();
    assert!(s[..4].iter().all(|&v| v == 0.0), "{s:?}");
    assert!(f.rings(), "{s:?}");
    f.reset();
    assert!(!f.rings());
}

/// The one-sample feedback delay slides the peak below FREQ at high FREQ
/// (spec: accepted, and pinned here): at 8 kHz, Q 1.
const NOTCH2_PEAK_AT_8K: f64 = 0.834;

#[test]
fn notch2_peak_slides_below_freq_as_pinned() {
    let hz = notch2_peak(&notch2_power(8000.0, 1.0));
    let ratio = hz / 8000.0;
    println!("NOTCH2 8 kHz Q 1: peak {hz:.1} Hz, {ratio:.4} × FREQ");
    assert!(
        (ratio / NOTCH2_PEAK_AT_8K - 1.0).abs() <= 0.02,
        "{ratio:.4} × FREQ"
    );
}
