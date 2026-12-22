// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The firmware's PRISM against the prototype the owner approved by ear.

use super::recipe::{self, AttackRecipe};
use chimera_engine::dsp::prism::strike::{self, Strike, StrikeRecipe};
use chimera_hal::BLOCK_SIZE;

const C4: f32 = 261.625_58;

fn correlation(one: &[f32], other: &[f32]) -> f32 {
    let dot = |left: &[f32], right: &[f32]| left.iter().zip(right).map(|(lhs, rhs)| lhs * rhs).sum::<f32>();
    dot(one, other) / (dot(one, one) * dot(other, other)).sqrt()
}

fn peak(signal: &[f32]) -> f32 {
    signal.iter().fold(0.0f32, |most, sample| most.max(sample.abs()))
}

fn rms(signal: &[f32]) -> f32 {
    (signal.iter().map(|sample| sample * sample).sum::<f32>() / signal.len() as f32).sqrt()
}

fn firmware(recipe: &'static StrikeRecipe, len: usize) -> Vec<f32> {
    let mut strike = Strike::start(recipe, C4, 1);
    let mut out = Vec::new();
    while out.len() < len {
        let mut block = [0.0; BLOCK_SIZE];
        strike.render(&mut block);
        out.extend_from_slice(&block);
    }
    out.truncate(len);
    out
}

/// The same recipe with its noise silenced, on both sides.
fn tonal_only(proto: &AttackRecipe, fw: &StrikeRecipe) -> (&'static AttackRecipe, &'static StrikeRecipe) {
    let proto = Box::leak(Box::new(AttackRecipe { noise_level: 0.0, ..*proto }));
    let fw = Box::leak(Box::new(StrikeRecipe { noise_level: 0.0, ..*fw }));
    (proto, fw)
}

/// RMS in 10 ms windows, in dB.
fn envelope_db(signal: &[f32]) -> Vec<f32> {
    signal.chunks(480).map(|window| 20.0 * (rms(window) + 1e-9).log10()).collect()
}

#[test]
fn strike_matches_prototype() {
    let pairs: [(&AttackRecipe, &'static StrikeRecipe); 4] =
        [(&recipe::GLASS, &strike::GLASS), (&recipe::TINE, &strike::TINE), (&recipe::CHIFF, &strike::CHIFF), (&recipe::WOOD, &strike::WOOD)];
    let mut misses = Vec::new();
    for (proto, fw) in pairs {
        let reference = recipe::render_attack(proto, C4);
        let ours = firmware(fw, reference.len());
        let db = 20.0 * (peak(&ours) / peak(&reference)).log10();
        println!("{}: peak {db:+.2} dB (gain {:.4} would land 0 dB)", proto.name, fw.gain * peak(&reference) / peak(&ours));
        if db.abs() >= 0.5 {
            misses.push(format!("{} peak {db:+.2} dB", proto.name));
        }
        let (proto_tonal, fw_tonal) = tonal_only(proto, fw);
        if proto.partials.iter().any(|partial| partial.level > 0.0) {
            let reference_tonal = recipe::render_attack(proto_tonal, C4);
            let ours_tonal = firmware(fw_tonal, reference_tonal.len());
            let corr = correlation(&reference_tonal, &ours_tonal);
            println!("{}: tonal correlation {corr:.4}", proto.name);
            if corr < 0.98 {
                misses.push(format!("{} tonal correlation {corr:.4}", proto.name));
            }
        }
        for (window, (want, got)) in envelope_db(&reference).iter().zip(envelope_db(&ours)).enumerate().take(12) {
            if (want - got).abs() >= 3.0 {
                misses.push(format!("{} window {window}: {want:.1} vs {got:.1} dB", proto.name));
            }
        }
    }
    assert!(misses.is_empty(), "{misses:#?}");
}


#[test]
fn period_matches_prototype() {
    use chimera_engine::dsp::prism::period::{self, PERIOD_LEN, Period};
    let mut ours: Period = [0; PERIOD_LEN + 1];
    for note in [48u8, 60, 72] {
        let hz = 440.0 * 2f32.powf((f32::from(note) - 69.0) / 12.0);
        let pairs: [(Vec<f32>, period::LoopRecipe); 5] = [
            (recipe::render_harmonics(&[(1, 1.0), (3, 0.5), (4, 0.35), (7, 0.2)], hz), period::RING),
            (recipe::render_harmonics(&[(1, 1.0), (2, 0.25), (3, 0.06)], hz), period::KEYS),
            (recipe::render_harmonics(&[(1, 1.0), (3, 0.3)], hz), period::RING_HIGH),
            (recipe::render_vowel(&recipe::VOWEL_AH, hz), period::VOWEL_AH),
            (recipe::render_vowel(&recipe::VOWEL_OO, hz), period::VOWEL_OO),
        ];
        for (idx, (reference, loop_recipe)) in pairs.iter().enumerate() {
            period::build(loop_recipe, hz, &mut ours);
            let ours_f: Vec<f32> = ours[..PERIOD_LEN].iter().map(|&sample| f32::from(sample)).collect();
            let corr = correlation(reference, &ours_f);
            assert!(corr >= 0.999, "recipe {idx} note {note}: {corr:.5}");
        }
    }
}
