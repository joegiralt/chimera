// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::tone::{Env, FilterMode, Lfo, Tone, ToneParams, Wave};
use std::sync::Arc;

const RATE: usize = 48_000;

fn flat() -> Env {
    Env { times_s: [0.0, 0.0, 0.0, 0.0], levels: [1.0, 1.0, 1.0, 0.0] }
}

fn still() -> Env {
    Env { times_s: [0.0; 4], levels: [0.0; 4] }
}

fn plain(wave: Wave) -> ToneParams {
    ToneParams {
        wave,
        coarse_st: 0.0,
        fine_cents: 0.0,
        level: 1.0,
        pan: 0.0,
        pitch_env: still(),
        pitch_env_cents: 0.0,
        filter: FilterMode::Off,
        cutoff_hz: 20_000.0,
        reso: 0.0,
        filter_env: still(),
        filter_env_oct: 0.0,
        vel_to_cutoff_oct: 0.0,
        amp_env: flat(),
        vel_to_amp: 0.0,
        lfos: [Lfo::OFF, Lfo::OFF],
    }
}

/// The left channel of `len` samples, the key held throughout.
fn left(params: &ToneParams, note: u8, len: usize) -> Vec<f32> {
    let mut tone = Tone::start(params, note, 1.0);
    let mut out_l = vec![0.0; len];
    let mut out_r = vec![0.0; len];
    tone.render(&mut out_l, &mut out_r);
    out_l
}

fn largest_step(signal: &[f32]) -> f32 {
    signal.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max)
}

/// Three one-pole highpasses at 2 kHz, then RMS: the energy above 2 kHz.
fn rms_above_2k(signal: &[f32]) -> f32 {
    let coeff = (-core::f32::consts::TAU * 2_000.0 / RATE as f32).exp();
    let mut stage: Vec<f32> = signal.to_vec();
    for _ in 0..3 {
        let (mut last_in, mut last_out) = (0.0f32, 0.0f32);
        for sample in &mut stage {
            let out = coeff * (last_out + *sample - last_in);
            last_in = *sample;
            last_out = out;
            *sample = out;
        }
    }
    (stage.iter().map(|sample| sample * sample).sum::<f32>() / stage.len() as f32).sqrt()
}

#[test]
fn table_sine_plays_at_pitch() {
    let out = left(&plain(Wave::Table(0)), 69, RATE);
    let rising = out.windows(2).filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0).count();
    assert!((439..=441).contains(&rising), "{rising} rising crossings");
}

#[test]
fn low_lp_cuts_harmonics() {
    let saw = 9; // RECIPES' SAW
    let open = rms_above_2k(&left(&plain(Wave::Table(saw)), 45, RATE));
    let mut closed = plain(Wave::Table(saw));
    closed.filter = FilterMode::Lp;
    closed.cutoff_hz = 200.0;
    let shut = rms_above_2k(&left(&closed, 45, RATE));
    let drop_db = 20.0 * (open / shut).log10();
    assert!(drop_db >= 24.0, "only {drop_db:.1} dB");
}

#[test]
fn one_shot_gives_tone_back() {
    let shot: Arc<[f32]> = (0..4_800).map(|idx| (idx as f32 * 0.05).sin()).collect();
    let mut tone = Tone::start(&plain(Wave::OneShot(shot)), 60, 1.0);
    let mut out_l = vec![0.0; 4_800 + 64];
    let mut out_r = out_l.clone();
    tone.render(&mut out_l, &mut out_r);
    assert!(tone.done());
}

#[test]
fn cutoff_sweep_is_smooth() {
    let mut params = plain(Wave::Table(0));
    params.filter = FilterMode::Lp;
    params.cutoff_hz = 100.0;
    params.filter_env = Env { times_s: [0.01, 0.0, 0.0, 0.0], levels: [1.0, 1.0, 1.0, 0.0] };
    params.filter_env_oct = 6.0;
    let out = left(&params, 45, RATE / 10);
    assert!(largest_step(&out) < 0.05, "step {}", largest_step(&out));
}

#[test]
fn extremes_stay_finite() {
    let mut seed = 1u32;
    let cycle: Vec<f32> = (0..256)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0
        })
        .collect();
    let mut params = plain(Wave::Cycle(cycle));
    params.filter = FilterMode::Lp;
    params.cutoff_hz = 23_000.0;
    params.reso = 1.0;
    let out = left(&params, 60, 2 * RATE);
    assert!(out.iter().all(|sample| sample.is_finite() && sample.abs() < 8.0));
}

#[test]
fn early_release_has_no_jump() {
    let mut params = plain(Wave::Table(0));
    params.amp_env = Env { times_s: [0.05, 0.0, 0.0, 0.2], levels: [1.0, 1.0, 1.0, 0.0] };
    let mut tone = Tone::start(&params, 33, 1.0);
    let held = RATE / 200; // 5 ms
    let mut out_l = vec![0.0; held + 480];
    let mut out_r = out_l.clone();
    tone.render(&mut out_l[..held], &mut out_r[..held]);
    tone.release();
    tone.render(&mut out_l[held..], &mut out_r[held..]);
    let around = &out_l[held - 8..held + 8];
    assert!(largest_step(around) < 0.01, "step {}", largest_step(around));
}
