// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

use super::spring::Coil;
use crate::drums::{knobs, run_hit};

fn render(id: Id, set: usize) -> Vec<f32> {
    let (_, k, _) = settings(id)[set];
    run_hit(build(id, knobs(id, k), 1.0, 1, None), max_s(id))
}

#[test]
fn every_hit_is_finite_bounded_and_ends() {
    flush_denormals();
    for id in IDS {
        for s in 0..settings(id).len() {
            let x = render(id, s);
            let pk = x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
            assert!(x.iter().all(|v| v.is_finite()), "{id:?} {s}");
            assert!(pk < 1.0 && pk > 0.01, "{id:?} {s}: peak {pk}");
            let tail = &x[x.len() - B..];
            let t = tail.iter().fold(0.0f32, |a, v| a.max(v.abs()));
            assert!(
                t < 0.02,
                "{id:?} {s}: still {t} at {} s",
                x.len() as f32 / FS
            );
        }
    }
}

/// A ring's coefficients reach `aim`'s target in one block, a sample
/// at a time.
#[test]
fn ring_glides_to_its_aim_in_a_block() {
    let mut r = Ring::<2>::new();
    r.ratio = [1.0, 2.0];
    r.amp = [1.0, 0.5];
    r.t60 = [1.0, 0.5];
    r.aim(200.0);
    r.aim(300.0);
    let mut last = r.c[0][0];
    for _ in 0..B {
        r.tick(0.0);
        assert!(r.c[0][0] < last);
        last = r.c[0][0];
    }
    let t = r.target(0, 300.0);
    assert!((r.c[0][0] - t[0]).abs() < 1e-5);
    r.tick(0.0);
    assert_eq!(r.c[0][0], last, "holds once there");
}

/// The bayan's swoop raises its pitch: zero crossings late in the hit
/// come faster than early.
#[test]
fn swoop_rises() {
    let x = render(Id::BodyTabla, 2);
    let rate = |a: f32, b: f32| {
        let s = &x[(a * FS) as usize..(b * FS) as usize];
        s.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32 / (b - a)
    };
    assert!(rate(0.45, 0.6) > 1.3 * rate(0.02, 0.1));
}

/// The level of `f` in `x[a..b]` s (Goertzel, Hann window).
fn tone(x: &[f32], f: f32, a: f32, b: f32) -> f32 {
    let s = &x[(a * FS) as usize..(b * FS) as usize];
    let w = core::f32::consts::TAU * f / FS;
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    let n = s.len() as f32;
    for (i, v) in s.iter().enumerate() {
        let h = 0.5 - 0.5 * (core::f32::consts::TAU * i as f32 / n).cos();
        let y = (v * h) as f64 + 2.0 * (w as f64).cos() * s1 - s2;
        (s2, s1) = (s1, y);
    }
    ((s1 * s1 + s2 * s2 - 2.0 * (w as f64).cos() * s1 * s2).sqrt() / n as f64) as f32
}

/// The steel pan's octave blooms in: its share of the fundamental
/// grows after the strike.
#[test]
fn octave_blooms() {
    let x = render(Id::BodyPan, 0);
    let f0 = hz(72.0 / 127.0);
    let early = tone(&x, 2.0 * f0, 0.0, 0.03) / tone(&x, f0, 0.0, 0.03);
    let late = tone(&x, 2.0 * f0, 0.1, 0.2) / tone(&x, f0, 0.1, 0.2);
    println!("octave share {early:.3} -> {late:.3}");
    assert!(late > 1.2 * early);
}

/// The gong's pitch falls as it rings.
#[test]
fn gong_glides_down() {
    let x = render(Id::BodyGong, 0);
    let f0 = hz(40.0 / 127.0);
    let at = |t: f32| {
        (0..=40)
            .map(|c| f0 * ((c as f32 * 10.0) / 1200.0).exp2())
            .max_by(|a, b| tone(&x, *a, t, t + 0.4).total_cmp(&tone(&x, *b, t, t + 0.4)))
            .unwrap()
    };
    let (a, b) = (at(0.0), at(3.0));
    println!("gong {a:.1} Hz -> {b:.1} Hz (note {f0:.1})");
    assert!(a > b * 1.03);
}

/// The motor's tremolo moves the vibraphone's level at RATE.
#[test]
fn vibes_tremolo() {
    let x = render(Id::BodyBar, 1);
    let env: Vec<f32> = x[..(3.0 * FS) as usize]
        .chunks(480)
        .map(|c| (c.iter().map(|v| v * v).sum::<f32>() / 480.0).sqrt())
        .collect();
    // Detrended by the ring's own fall: the level's wobble a block.
    let r: Vec<f32> = env.windows(2).map(|w| w[1] / w[0].max(1e-9)).collect();
    let dev = r.iter().map(|v| (v - 1.0).abs()).sum::<f32>() / r.len() as f32;
    println!("vibes level wobble {dev:.3} per 10 ms");
    assert!(dev > 0.02);
}

/// A spring's pass is a falling chirp: its highs arrive before its
/// lows (the allpasses delay the lows most), ~1 ms and ~12 ms apart
/// at CHIRP 70.
#[test]
fn spring_chirps_fall() {
    let eta = expo(1.0 - 70.0 / 127.0, 0.03, 0.4) - 1.0;
    let mut c = Coil::new(110.0, eta, 1.0, 14_000.0);
    c.g = 0.0;
    let x: Vec<f32> = (0..(0.05 * FS) as usize)
        .map(|n| c.tick(if n == 0 { 1.0 } else { 0.0 }))
        .collect();
    let when = |f: f32| {
        (0..80)
            .map(|i| i as f32 * 0.0005)
            .max_by(|a, b| tone(&x, f, *a, a + 0.004).total_cmp(&tone(&x, f, *b, b + 0.004)))
            .unwrap()
    };
    let (hi, lo) = (when(3000.0), when(300.0));
    println!("chirp: 3 kHz at {hi:.4} s, 300 Hz at {lo:.4} s");
    assert!(lo > hi + 0.006);
}

/// Print each FILTER PING TYPE's ring length over DECAY (calibration).
#[test]
#[ignore]
fn ring_lengths() {
    flush_denormals();
    for t in 0..3 {
        for d in [0u8, 32, 64, 96, 127] {
            let k: Knobs = knobs(Id::FilterPing, &[55, d, 0, 0, 0, t * 60, 0, 10]);
            let mut p = ping(k, 1.0, 1);
            p.env = Decay::t60(1e3);
            let x = run_hit(Box::new(p), 6.0);
            let pk = x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
            let end = x.iter().rposition(|v| v.abs() > pk * 1e-3).unwrap_or(0);
            println!(
                "type {t} decay {d}: peak {pk:.3}, -60 dB at {:.3} s",
                end as f32 / FS
            );
        }
    }
}
