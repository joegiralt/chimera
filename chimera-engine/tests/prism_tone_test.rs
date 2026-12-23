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

/// Power below `below_hz` over the whole, in dB: a Hann window, a plain
/// DFT up to `below_hz` and Parseval for the whole.
fn db_below(signal: &[f32], below_hz: f32) -> f32 {
    let len = signal.len();
    let windowed: Vec<f32> = signal
        .iter()
        .enumerate()
        .map(|(idx, sample)| {
            let hann = 0.5 - 0.5 * (core::f32::consts::TAU * idx as f32 / len as f32).cos();
            sample * hann
        })
        .collect();
    let whole = windowed.iter().map(|sample| sample * sample).sum::<f32>() * len as f32;
    let top_bin = (below_hz * len as f32 / RATE as f32) as usize;
    let below: f32 = (1..top_bin)
        .map(|bin| {
            let (re, im) =
                windowed
                    .iter()
                    .enumerate()
                    .fold((0.0f32, 0.0f32), |(re, im), (idx, sample)| {
                        let angle =
                            core::f32::consts::TAU * (bin * idx % len) as f32 / len as f32;
                        (re + sample * angle.cos(), im - sample * angle.sin())
                    });
            2.0 * (re * re + im * im)
        })
        .sum();
    10.0 * (below / whole).log10()
}

/// A RING loop near B6 with its pitch envelope at full depth, then a
/// whole-tone bend: built for its note's pitch, its 4th and 7th partials
/// pass Nyquist and fold below the fundamental.
#[test]
fn loop_reaching_up_does_not_fold() {
    use chimera_engine::dsp::prism::params::depth_cents;
    use chimera_engine::dsp::prism::period::RING;
    let settings = ToneSettings {
        pitch_env: EnvSettings::GATE,
        pitch_env_cents: depth_cents(127),
        ..ToneSettings::plain(WaveSource::Loop(&RING))
    };
    let note = 95u8;
    let mut tone = Tone::new();
    tone.start(&settings, note, 1.0, 1);
    let bent = ToneSettings {
        coarse_st: 2.0,
        ..settings
    };
    let out = play(&mut tone, &bent, RATE / 5);
    let fundamental = 440.0
        * 2f32.powf((f32::from(note) - 69.0 + 2.0) / 12.0 + depth_cents(127) / 1_200.0);
    let folded = db_below(&out[RATE / 10..], 0.9 * fundamental);
    assert!(folded < -60.0, "{folded:.1} dB below {fundamental:.0} Hz");
}

/// The level of a fixed-pitch tone at `note` over middle C's, in dB.
fn key_bias_db(key_bias_db: f32, note: u8) -> f32 {
    let settings = ToneSettings {
        key_follow: 0.0,
        key_bias_db,
        ..ToneSettings::plain(WaveSource::Table(WaveId::W1))
    };
    let level = |note| rms(&hold(&settings, note, RATE / 10)[RATE / 20..]);
    20.0 * (level(note) / level(60)).log10()
}

/// A.KEYB boosts by 12 dB at most; its cut is not held.
#[test]
fn key_bias_boost_has_a_ceiling() {
    for (bias, note) in [(12.0, 127u8), (-12.0, 0)] {
        let boost = key_bias_db(bias, note);
        assert!(boost <= 12.05, "{bias:+} dB/oct at {note}: {boost:+.1} dB");
    }
    for (bias, note) in [(-12.0, 127u8), (12.0, 0)] {
        let cut = key_bias_db(bias, note);
        assert!(cut <= -59.0, "{bias:+} dB/oct at {note}: {cut:+.1} dB");
    }
}

/// A slow CC sweep on CUTOFF at full resonance: each 7-bit step glides
/// as a knob does, never a one-block ramp and a plateau.
#[test]
fn cutoff_cc_steps_glide() {
    use chimera_engine::dsp::modulator::law::CUTOFF_HZ;
    let bin_oct = (20_000.0f32 / CUTOFF_HZ.min).log2() / 127.0;
    let cutoff_at = |cc: u8| CUTOFF_HZ.min * 2f32.powf(bin_oct * f32::from(cc));
    let settings = ToneSettings {
        filter: FilterMode::Lp,
        reso: 1.0,
        cutoff_hz: cutoff_at(40),
        ..ToneSettings::plain(WaveSource::Table(WaveId::SAW))
    };
    let octave_of =
        |gain: f32| (gain.atan() * RATE as f32 / core::f32::consts::PI).log2();
    let mut tone = Tone::new();
    tone.start(&settings, 45, 1.0, 1);
    play(&mut tone, &settings, 16 * BLOCK_SIZE);
    let mut last = octave_of(tone.filter_gain());
    let mut moves = Vec::new();
    for cc in 41..=100u8 {
        let stepped = ToneSettings {
            cutoff_hz: cutoff_at(cc),
            ..settings
        };
        for _ in 0..8 {
            play(&mut tone, &stepped, BLOCK_SIZE);
            let now = octave_of(tone.filter_gain());
            moves.push((now - last) / bin_oct);
            last = now;
        }
    }
    let swept = &moves[moves.len() / 2..];
    let most = swept.iter().copied().fold(0.0f32, f32::max);
    let least = swept.iter().copied().fold(f32::MAX, f32::min);
    assert!(most <= 0.25, "a block moved {most:.2} of a CC step");
    assert!(least >= 0.5 * most, "plateau: {least:.3} against {most:.3}");
}

#[test]
fn cutoff_glides_as_a_knob() {
    use chimera_engine::block::GlideMs;
    use chimera_engine::dsp::knobs::coeff;
    use chimera_engine::dsp::prism::tone::CUTOFF_GLIDE_KEEP;
    let knob = coeff(GlideMs::KNOB, RATE as u32);
    assert!((CUTOFF_GLIDE_KEEP - knob).abs() < 1e-6, "{CUTOFF_GLIDE_KEEP} vs {knob}");
}
