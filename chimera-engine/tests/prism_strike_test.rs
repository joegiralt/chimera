// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_engine::dsp::prism::strike::{GLASS, Partial, Strike, StrikeRecipe};
use chimera_hal::BLOCK_SIZE;
use core::f32::consts::TAU;

const C4: f32 = 261.625_58;

fn play(recipe: &'static StrikeRecipe, note_hz: f32, blocks: usize) -> (Vec<f32>, bool) {
    let mut strike = Strike::start(recipe, note_hz, 1);
    let mut out = Vec::with_capacity(blocks * BLOCK_SIZE);
    for _ in 0..blocks {
        let mut block = [0.0; BLOCK_SIZE];
        strike.render(&mut block);
        out.extend_from_slice(&block);
    }
    (out, strike.done())
}

fn pure(ratio: f32) -> &'static StrikeRecipe {
    Box::leak(Box::new(StrikeRecipe {
        partials: Box::leak(Box::new([Partial {
            ratio,
            level: 1.0,
            decay_s: 1.0,
        }])),
        noise_level: 0.0,
        noise_hz: 1_000.0,
        noise_q: 1.0,
        noise_decay_s: 0.01,
        len_s: 0.15,
        gain: 1.0,
    }))
}

fn crossings(signal: &[f32]) -> usize {
    signal
        .windows(2)
        .filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0)
        .count()
}

/// Power at `hz` by Goertzel, Hann-windowed so strong partials do not
/// leak into the bin.
fn power_at(signal: &[f32], hz: f32) -> f32 {
    let len = signal.len() as f32;
    let coeff = 2.0 * (TAU * hz / 48_000.0).cos();
    let (mut prev, mut prev2) = (0.0f32, 0.0f32);
    for (idx, &sample) in signal.iter().enumerate() {
        let hann = 0.5 - 0.5 * (TAU * idx as f32 / len).cos();
        let next = sample * hann + coeff * prev - prev2;
        prev2 = prev;
        prev = next;
    }
    prev2 * prev2 + prev * prev - coeff * prev * prev2
}

#[test]
fn strike_is_finished_by_its_length() {
    let blocks = (0.15f32 * 48_000.0 / BLOCK_SIZE as f32).ceil() as usize;
    let (out, done) = play(&GLASS, C4, blocks);
    assert!(done, "not done after {blocks} blocks");
    let end = (0.15 * 48_000.0) as usize;
    assert!(
        out[end - 8..end].iter().all(|sample| sample.abs() < 1e-3),
        "{:?}",
        &out[end - 8..end]
    );
    assert!(out[end..].iter().all(|&sample| sample == 0.0));
}

#[test]
fn strike_tracks_pitch() {
    let recipe = pure(1.0);
    let window = 960; // 20 ms
    let (low, _) = play(recipe, C4, 16);
    let (high, _) = play(recipe, 2.0 * C4, 16);
    let ratio = crossings(&high[..window]) as f32 / crossings(&low[..window]) as f32;
    assert!((ratio - 2.0).abs() < 0.2, "{ratio}");
}

#[test]
fn no_partial_above_top() {
    let c8 = 4_186.0;
    // GLASS with its noise silenced: the burst is broadband by design.
    let tonal: &'static StrikeRecipe = Box::leak(Box::new(StrikeRecipe {
        noise_level: 0.0,
        ..GLASS
    }));
    let (out, _) = play(tonal, c8, 64);
    // GLASS's 5.40 partial would sit at 22.6 kHz, its 8.93 one alias down.
    let folded = 48_000.0 - 8.93 * c8;
    let total: f32 =
        out.iter().map(|sample| sample * sample).sum::<f32>() * out.len() as f32 / 2.0 * 0.375;
    for hz in [5.40 * c8, folded] {
        let db = 10.0 * (power_at(&out, hz) / total).log10();
        assert!(db < -80.0, "{hz:.0} Hz at {db:.1} dB");
    }
}
