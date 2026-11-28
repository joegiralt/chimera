// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The engine's oscillator `k` alone under a WAVE sweep at SHAPE `s`,
/// against the triangle-kernel reference along its own phase (as
/// `va_osc_test`'s `tracks`): max error.
fn wave_tracks(k: usize, s: f32) -> f64 {
    let base = VaParams {
        shape: [s; 2],
        amount: k as f32,
        ..sine()
    };
    let y = take(A4, base, SWEEP_LEN, |b, p| p.wave[k] = ramp_at(b, 0.0, 1.0));
    let n = y.len();
    // the engine's phase, replayed in f32: STAB 1 starts it at 0
    let inc = 440.0f32 * (1.0 / 48_000.0f32);
    let mut phase = vec![0.0f64];
    let mut p = 0.0f32;
    for _ in 0..n {
        p += inc;
        if p >= 1.0 {
            p -= 1.0;
        }
        phase.push(f64::from(p));
    }
    // tick i (1-based) plays WAVE (i − PRE·B)/(SWEEP·B), from block PRE on
    let set = |t: f64| {
        // `Unit` clamps it to 0..=1
        let w = (t - (PRE * B) as f64) / (SWEEP * B) as f64;
        Morph {
            wave: Unit::new(w as f32),
            shape: Unit::new(s),
        }
    };
    let f = |t: f64| {
        let i = (t.max(0.0) as usize).min(n);
        let q = (phase[i] + f64::from(inc) * (t - i as f64)).rem_euclid(1.0);
        f64::from(wave_at(q as f32, set(t), inc).0)
    };
    let reference = tri_reference(f, n + 1);
    (3..=n)
        .map(|i| (f64::from(y[i - 1]) - reference[i]).abs())
        .fold(0.0, f64::max)
}

#[test]
fn wave_sweeps_track_the_oscillator() {
    for k in 0..2 {
        for s in [0.0, 0.5, 1.0] {
            let e = wave_tracks(k, s);
            println!("WAVE{} sweep at SHAPE {s}: {e:.2e}", k + 1);
            assert!(e <= 2e-3, "WAVE{} SHAPE {s}: {e}", k + 1);
        }
    }
}

/// WAVE driven past two segment boundaries every block (an audio-rate
/// LFO on WAVE): each block splits into three runs, and the render stays
/// finite and peak-safe in every MODE, with SHAPE moving too.
#[test]
fn wave_crossing_segments_every_block_stays_safe() {
    for mode in VaMode::ALL {
        let base = VaParams {
            mode,
            fine: [0.0, 6.0],
            ..VaParams::default()
        };
        let y = take(A4, base, 300, |b, p| {
            let w = if b % 2 == 0 { 0.0 } else { 1.0 };
            p.wave = [w, 1.0 - w];
            p.shape = [(b % 7) as f32 / 6.0; 2];
        });
        assert!(y.iter().all(|v| v.is_finite()), "{mode:?}");
        assert!(peak(&y) <= 0.95, "{mode:?}: {}", peak(&y));
        assert!(rms(&y) > 1e-3, "{mode:?}");
    }
}
