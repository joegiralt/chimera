// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::recipe::{GLASS, VOWEL_AH, render_attack, render_vowel};
use core::f32::consts::TAU;

/// The amplitude of harmonic `harmonic` in one period.
fn harmonic_level(cycle: &[f32], harmonic: usize) -> f32 {
    let len = cycle.len() as f32;
    let (re, im) = cycle
        .iter()
        .enumerate()
        .fold((0.0f32, 0.0f32), |(re, im), (idx, sample)| {
            let angle = TAU * harmonic as f32 * idx as f32 / len;
            (re + sample * angle.cos(), im + sample * angle.sin())
        });
    2.0 * (re * re + im * im).sqrt() / len
}

#[test]
fn attack_is_short() {
    assert!(render_attack(&GLASS, 261.63).len() <= 7_200);
}

#[test]
fn attack_fades_to_silence() {
    let shot = render_attack(&GLASS, 261.63);
    let tail = shot[shot.len() - 8..]
        .iter()
        .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    assert!(tail < 0.001, "tail {tail}");
}

#[test]
fn vowel_peaks_at_first_formant() {
    let cycle = render_vowel(&VOWEL_AH, 110.0);
    let strongest = (1..=12)
        .max_by(|&one, &other| {
            harmonic_level(&cycle, one).total_cmp(&harmonic_level(&cycle, other))
        })
        .unwrap();
    assert!(strongest == 6 || strongest == 7, "harmonic {strongest}");
}

#[test]
fn vowel_is_band_limited() {
    let cycle = render_vowel(&VOWEL_AH, 1_760.0);
    let loudest = (1..=11)
        .map(|harmonic| harmonic_level(&cycle, harmonic))
        .fold(0.0, f32::max);
    for harmonic in 12..128 {
        let db = 20.0 * (harmonic_level(&cycle, harmonic) / loudest).log10();
        assert!(db < -90.0, "harmonic {harmonic} at {db:.1} dB");
    }
}
