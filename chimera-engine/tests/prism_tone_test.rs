// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_engine::dsp::algo::waves::WaveId;
use chimera_engine::dsp::prism::env::EnvSettings;
use chimera_engine::dsp::prism::strike::GLASS;
use chimera_engine::dsp::prism::svf::FilterMode;
use chimera_engine::dsp::prism::tone::{Tone, ToneSettings, WaveSource};
use chimera_hal::BLOCK_SIZE;

const RATE: usize = 48_000;

fn hold(settings: &ToneSettings, note: u8, len: usize) -> Vec<f32> {
    let mut tone = Tone::new();
    tone.start(settings, note, 1.0, 1);
    play(&mut tone, settings, len)
}

fn play(tone: &mut Tone, settings: &ToneSettings, len: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        let (mut left, mut right) = ([0.0; BLOCK_SIZE], [0.0; BLOCK_SIZE]);
        tone.render(settings, &mut left, &mut right);
        out.extend_from_slice(&left);
    }
    out.truncate(len);
    out
}

fn largest_step(signal: &[f32]) -> f32 {
    signal
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max)
}

/// RMS after three one-pole high-passes at 2 kHz.
fn rms_above_2k(signal: &[f32]) -> f32 {
    let coeff = (-core::f32::consts::TAU * 2_000.0 / RATE as f32).exp();
    let mut stage = signal.to_vec();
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

fn rms(signal: &[f32]) -> f32 {
    (signal.iter().map(|sample| sample * sample).sum::<f32>() / signal.len() as f32).sqrt()
}

#[test]
fn table_sine_plays_at_pitch() {
    let out = hold(
        &ToneSettings::plain(WaveSource::Table(WaveId::W1)),
        69,
        RATE,
    );
    let rising = out
        .windows(2)
        .filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0)
        .count();
    assert!((439..=441).contains(&rising), "{rising} rising crossings");
}

#[test]
fn low_lp_cuts_harmonics() {
    let open = rms_above_2k(&hold(
        &ToneSettings::plain(WaveSource::Table(WaveId::SAW)),
        45,
        RATE,
    ));
    let closed = ToneSettings {
        filter: FilterMode::Lp,
        cutoff_hz: 200.0,
        ..ToneSettings::plain(WaveSource::Table(WaveId::SAW))
    };
    let shut = rms_above_2k(&hold(&closed, 45, RATE));
    let drop_db = 20.0 * (open / shut).log10();
    assert!(drop_db >= 24.0, "only {drop_db:.1} dB");
}

#[test]
fn strike_gives_tone_back() {
    let settings = ToneSettings::plain(WaveSource::Strike(&GLASS));
    let mut tone = Tone::new();
    tone.start(&settings, 60, 1.0, 1);
    assert!(tone.sounding());
    play(&mut tone, &settings, RATE / 5);
    assert!(
        !tone.sounding(),
        "a held strike is still billed after 200 ms"
    );
}

#[test]
fn cutoff_sweep_is_smooth() {
    let settings = ToneSettings {
        filter: FilterMode::Lp,
        cutoff_hz: 100.0,
        filter_env: EnvSettings {
            times_s: [0.01, 0.0, 0.0, 0.0],
            levels: [1.0, 1.0, 1.0, 0.0],
        },
        filter_env_oct: 6.0,
        ..ToneSettings::plain(WaveSource::Table(WaveId::W1))
    };
    let out = hold(&settings, 45, RATE / 10);
    assert!(largest_step(&out) < 0.05, "step {}", largest_step(&out));
}

#[test]
fn extremes_stay_finite() {
    for mode in [FilterMode::Lp, FilterMode::Bp, FilterMode::Hp] {
        for note in [0u8, 127] {
            let settings = ToneSettings {
                filter: mode,
                cutoff_hz: 20_000.0,
                reso: 1.0,
                ..ToneSettings::plain(WaveSource::Table(WaveId::SAW))
            };
            let out = hold(&settings, note, 2 * RATE);
            assert!(
                out.iter()
                    .all(|sample| sample.is_finite() && sample.abs() < 8.0),
                "{mode:?} note {note}"
            );
        }
    }
}

#[test]
fn early_release_has_no_jump() {
    let settings = ToneSettings {
        amp_env: EnvSettings {
            times_s: [0.05, 0.0, 0.0, 0.2],
            levels: [1.0, 1.0, 1.0, 0.0],
        },
        ..ToneSettings::plain(WaveSource::Table(WaveId::W1))
    };
    let mut tone = Tone::new();
    tone.start(&settings, 33, 1.0, 1);
    let mut out = play(&mut tone, &settings, 4 * BLOCK_SIZE);
    tone.release();
    let held = out.len();
    out.extend(play(&mut tone, &settings, 8 * BLOCK_SIZE));
    let around = &out[held - 8..held + 8];
    assert!(largest_step(around) < 0.01, "step {}", largest_step(around));
}

#[test]
fn noise_tone_is_band_limited_by_its_filter() {
    let settings = ToneSettings {
        filter: FilterMode::Bp,
        cutoff_hz: 1_800.0,
        reso: 0.2,
        ..ToneSettings::plain(WaveSource::Noise)
    };
    let out = hold(&settings, 60, RATE);
    let total = rms(&out);
    assert!(total > 0.01, "silent");
    let high = rms_above_2k(&out);
    // the band's skirt above 2 kHz is real; far above it falls away
    let far = {
        let mut stage = out.clone();
        for _ in 0..4 {
            let coeff = (-core::f32::consts::TAU * 10_000.0 / RATE as f32).exp();
            let (mut last_in, mut last_out) = (0.0f32, 0.0f32);
            for sample in &mut stage {
                let next = coeff * (last_out + *sample - last_in);
                last_in = *sample;
                last_out = next;
                *sample = next;
            }
        }
        rms(&stage)
    };
    assert!(
        20.0 * (far / total).log10() < -20.0,
        "above 10 kHz {:.1} dB",
        20.0 * (far / total).log10()
    );
    assert!(high < total);
}

/// Host ns per tone-sample, SAW through a moving LP, best of five, for
/// the ledger: `--release -- --ignored`.
#[test]
#[ignore]
fn tone_cost() {
    let settings = ToneSettings {
        filter: FilterMode::Lp,
        cutoff_hz: 400.0,
        reso: 0.3,
        filter_env: EnvSettings::adsr(0.5, 0.5, 0.3, 0.2),
        filter_env_oct: 4.0,
        ..ToneSettings::plain(WaveSource::Table(WaveId::SAW))
    };
    let best = (0..5)
        .map(|_| {
            let mut tone = Tone::new();
            tone.start(&settings, 60, 1.0, 1);
            let started = std::time::Instant::now();
            let out = play(&mut tone, &settings, RATE);
            std::hint::black_box(out);
            started.elapsed().as_nanos() as f64 / RATE as f64
        })
        .fold(f64::MAX, f64::min);
    println!("tone {best:.1} ns/sample");
}
