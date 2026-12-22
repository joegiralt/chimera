// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The firmware's PRISM against the prototype the owner approved by ear.

use super::recipe::{self, AttackRecipe};
use chimera_engine::dsp::prism::strike::{self, Strike, StrikeRecipe};
use chimera_hal::BLOCK_SIZE;

const C4: f32 = 261.625_58;

fn correlation(one: &[f32], other: &[f32]) -> f32 {
    let dot = |left: &[f32], right: &[f32]| {
        left.iter()
            .zip(right)
            .map(|(lhs, rhs)| lhs * rhs)
            .sum::<f32>()
    };
    dot(one, other) / (dot(one, one) * dot(other, other)).sqrt()
}

fn peak(signal: &[f32]) -> f32 {
    signal
        .iter()
        .fold(0.0f32, |most, sample| most.max(sample.abs()))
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
fn tonal_only(
    proto: &AttackRecipe,
    fw: &StrikeRecipe,
) -> (&'static AttackRecipe, &'static StrikeRecipe) {
    let proto = Box::leak(Box::new(AttackRecipe {
        noise_level: 0.0,
        ..*proto
    }));
    let fw = Box::leak(Box::new(StrikeRecipe {
        noise_level: 0.0,
        ..*fw
    }));
    (proto, fw)
}

/// RMS in 10 ms windows, in dB.
fn envelope_db(signal: &[f32]) -> Vec<f32> {
    signal
        .chunks(480)
        .map(|window| 20.0 * (rms(window) + 1e-9).log10())
        .collect()
}

#[test]
fn strike_matches_prototype() {
    let pairs: [(&AttackRecipe, &'static StrikeRecipe); 4] = [
        (&recipe::GLASS, &strike::GLASS),
        (&recipe::TINE, &strike::TINE),
        (&recipe::CHIFF, &strike::CHIFF),
        (&recipe::WOOD, &strike::WOOD),
    ];
    let mut misses = Vec::new();
    for (proto, fw) in pairs {
        let reference = recipe::render_attack(proto, C4);
        let ours = firmware(fw, reference.len());
        let db = 20.0 * (peak(&ours) / peak(&reference)).log10();
        println!(
            "{}: peak {db:+.2} dB (gain {:.4} would land 0 dB)",
            proto.name,
            fw.gain * peak(&reference) / peak(&ours)
        );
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
        for (window, (want, got)) in envelope_db(&reference)
            .iter()
            .zip(envelope_db(&ours))
            .enumerate()
            .take(12)
        {
            if (want - got).abs() >= 3.0 {
                misses.push(format!(
                    "{} window {window}: {want:.1} vs {got:.1} dB",
                    proto.name
                ));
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
            (
                recipe::render_harmonics(&[(1, 1.0), (3, 0.5), (4, 0.35), (7, 0.2)], hz),
                period::RING,
            ),
            (
                recipe::render_harmonics(&[(1, 1.0), (2, 0.25), (3, 0.06)], hz),
                period::KEYS,
            ),
            (
                recipe::render_harmonics(&[(1, 1.0), (3, 0.3)], hz),
                period::RING_HIGH,
            ),
            (
                recipe::render_vowel(&recipe::VOWEL_AH, hz),
                period::VOWEL_AH,
            ),
            (
                recipe::render_vowel(&recipe::VOWEL_OO, hz),
                period::VOWEL_OO,
            ),
        ];
        for (idx, (reference, loop_recipe)) in pairs.iter().enumerate() {
            period::build(loop_recipe, hz, &mut ours);
            let ours_f: Vec<f32> = ours[..PERIOD_LEN]
                .iter()
                .map(|&sample| f32::from(sample))
                .collect();
            let corr = correlation(reference, &ours_f);
            assert!(corr >= 0.999, "recipe {idx} note {note}: {corr:.5}");
        }
    }
}

/// A prototype table tone in the firmware's settings.
fn table_settings(
    params: &super::tone::ToneParams,
) -> Option<chimera_engine::dsp::prism::tone::ToneSettings> {
    use super::tone::{FilterMode as ProtoMode, Wave};
    use chimera_engine::dsp::algo::waves::WaveId;
    use chimera_engine::dsp::prism::env::EnvSettings;
    use chimera_engine::dsp::prism::lfo::{LfoSettings, LfoShape};
    use chimera_engine::dsp::prism::svf::FilterMode;
    use chimera_engine::dsp::prism::tone::{ToneSettings, WaveSource};
    let Wave::Table(idx) = params.wave else {
        return None;
    };
    let env = |proto: super::tone::Env| EnvSettings {
        times_s: proto.times_s,
        levels: proto.levels,
    };
    let lfo = |proto: super::tone::Lfo| LfoSettings {
        shape: LfoShape::Tri,
        rate_hz: proto.rate_hz,
        delay_s: proto.delay_s,
        fade_s: proto.fade_s,
        key_trigger: true,
        to_pitch_cents: proto.to_pitch_cents,
        to_cutoff_oct: proto.to_cutoff_oct,
        to_amp: proto.to_amp,
    };
    Some(ToneSettings {
        coarse_st: params.coarse_st,
        fine_cents: params.fine_cents,
        level: params.level,
        pan: params.pan,
        pitch_env: env(params.pitch_env),
        pitch_env_cents: params.pitch_env_cents,
        filter: match params.filter {
            ProtoMode::Off => FilterMode::Off,
            ProtoMode::Lp => FilterMode::Lp,
            ProtoMode::Bp => FilterMode::Bp,
            ProtoMode::Hp => FilterMode::Hp,
        },
        cutoff_hz: params.cutoff_hz,
        reso: params.reso,
        filter_env: env(params.filter_env),
        filter_env_oct: params.filter_env_oct,
        vel_to_cutoff_oct: params.vel_to_cutoff_oct,
        amp_env: env(params.amp_env),
        vel_to_amp: params.vel_to_amp,
        lfos: [lfo(params.lfos[0]), lfo(params.lfos[1])],
        ..ToneSettings::plain(WaveSource::Table(WaveId::from_index(idx as u8)?))
    })
}

#[test]
fn table_tones_match_prototype() {
    use chimera_engine::dsp::prism::tone::Tone;
    let len = 48_000;
    let mut misses = Vec::new();
    for (patch, _) in super::sounds::phrases()
        .into_iter()
        .chain(super::classics::phrases())
    {
        for (letter, params) in ['A', 'B', 'C', 'D'].iter().zip(&patch.tones) {
            let Some(settings) = table_settings(params) else {
                continue;
            };
            let mut proto = super::tone::Tone::start(params, 60, 1.0);
            let (mut proto_l, mut proto_r) = (vec![0.0; len], vec![0.0; len]);
            proto.render(&mut proto_l, &mut proto_r);
            let mut tone = Tone::new();
            tone.start(&settings, 60, 1.0, 1);
            let mut ours = Vec::with_capacity(len);
            while ours.len() < len {
                let (mut left, mut right) = ([0.0; BLOCK_SIZE], [0.0; BLOCK_SIZE]);
                tone.render(&settings, &mut left, &mut right);
                ours.extend_from_slice(&left);
            }
            ours.truncate(len);
            let level_db = 20.0 * (rms(&ours) / rms(&proto_l)).log10();
            let moving = params.lfos.iter().any(|lfo| {
                lfo.to_pitch_cents != 0.0 || lfo.to_cutoff_oct != 0.0 || lfo.to_amp != 0.0
            });
            let corr = correlation(&proto_l, &ours);
            println!(
                "{} {letter}: level {level_db:+.2} dB, correlation {corr:.4}{}",
                patch.name,
                if moving { " (LFO: level only)" } else { "" }
            );
            if level_db.abs() > 1.0 || (!moving && corr < 0.98) {
                misses.push(format!(
                    "{} {letter}: {level_db:+.2} dB, {corr:.4}",
                    patch.name
                ));
            }
        }
    }
    assert!(misses.is_empty(), "{misses:#?}");
}
