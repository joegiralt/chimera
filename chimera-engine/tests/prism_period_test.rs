// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_engine::dsp::prism::ifft;
use chimera_engine::dsp::prism::period::{
    Headroom, KEYS, LoopRecipe, PERIOD_LEN, Period, RING, RING_HIGH, VOWEL_AH, VOWEL_OO, build,
};
use core::f32::consts::TAU;

const ALL: [LoopRecipe; 5] = [RING, KEYS, RING_HIGH, VOWEL_AH, VOWEL_OO];

fn note_hz(note: f32) -> f32 {
    440.0 * 2f32.powf((note - 69.0) / 12.0)
}

/// The amplitude of harmonic `harmonic` in one period.
fn harmonic_level(period: &Period, harmonic: usize) -> f32 {
    let (re, im) = period[..PERIOD_LEN].iter().enumerate().fold(
        (0.0f32, 0.0f32),
        |(re, im), (idx, &sample)| {
            let angle = TAU * (harmonic * idx) as f32 / PERIOD_LEN as f32;
            (
                re + f32::from(sample) * angle.cos(),
                im + f32::from(sample) * angle.sin(),
            )
        },
    );
    2.0 * (re * re + im * im).sqrt() / PERIOD_LEN as f32
}

#[test]
fn ifft_inverts_a_single_harmonic() {
    let mut re = [0.0f32; PERIOD_LEN];
    let mut im = [0.0f32; PERIOD_LEN];
    re[3] = 0.5;
    re[PERIOD_LEN - 3] = 0.5;
    ifft::inverse(&mut re, &mut im);
    for (idx, sample) in re.iter().enumerate() {
        let want = (TAU * 3.0 * idx as f32 / PERIOD_LEN as f32).cos();
        assert!((sample - want).abs() < 1e-4, "{idx}: {sample} vs {want}");
        assert!(im[idx].abs() < 1e-4);
    }
}

#[test]
fn vowel_follows_its_envelope_at_every_note() {
    let LoopRecipe::Vowel(formants) = VOWEL_AH else {
        panic!()
    };
    let envelope = |hz: f32| {
        formants
            .iter()
            .map(|formant| formant.gain * (-((hz - formant.hz) / formant.width_hz).powi(2)).exp())
            .sum::<f32>()
    };
    let mut period: Period = [0; PERIOD_LEN + 1];
    for note in 36..=84u8 {
        let f0 = note_hz(f32::from(note));
        build(&VOWEL_AH, f0, Headroom::NONE, &mut period);
        let by = |level: &dyn Fn(usize) -> f32| {
            (1..=12)
                .max_by(|&one, &other| level(one).total_cmp(&level(other)))
                .unwrap()
        };
        let strongest = by(&|harmonic| harmonic_level(&period, harmonic));
        let expected = by(&|harmonic| envelope(harmonic as f32 * f0));
        assert_eq!(strongest, expected, "note {note}");
    }
}

#[test]
fn nothing_above_top() {
    let mut period: Period = [0; PERIOD_LEN + 1];
    let f0 = note_hz(127.0 + 48.0).min(24_000.0);
    for recipe in ALL {
        build(&recipe, f0, Headroom::NONE, &mut period);
        let fundamental = harmonic_level(&period, 1).max(1.0);
        for harmonic in 2..PERIOD_LEN / 2 {
            if harmonic as f32 * f0 >= 20_000.0 {
                let db = 20.0 * (harmonic_level(&period, harmonic) / 32_767.0 + 1e-9).log10();
                assert!(
                    db < -90.0,
                    "harmonic {harmonic} at {db:.1} dB (fundamental {fundamental})"
                );
            }
        }
    }
    // A loop at a note whose RING's 3rd harmonic passes 20 kHz keeps only the fundamental.
    build(&RING, 8_000.0, Headroom::NONE, &mut period);
    assert!(harmonic_level(&period, 3) / harmonic_level(&period, 1) < 1e-3);
}

#[test]
fn extremes_are_finite() {
    let mut period: Period = [0; PERIOD_LEN + 1];
    for recipe in ALL {
        for note in [0.0, 127.0] {
            build(&recipe, note_hz(note), Headroom::NONE, &mut period);
            let peak = period
                .iter()
                .map(|sample| sample.unsigned_abs())
                .max()
                .unwrap();
            assert!(peak == 32_767 || peak == 0, "{peak}");
            assert_eq!(period[PERIOD_LEN], period[0], "guard sample");
        }
    }
}

/// Host time of one vowel build, for the ledger: `--release -- --ignored`.
#[test]
#[ignore]
fn period_build_cost() {
    let mut period: Period = [0; PERIOD_LEN + 1];
    let started = std::time::Instant::now();
    for note in 0..1_000 {
        build(
            &VOWEL_AH,
            note_hz(36.0 + (note % 48) as f32),
            Headroom::NONE,
            &mut period,
        );
    }
    println!(
        "period build {:.1} µs",
        started.elapsed().as_secs_f64() * 1e3
    );
}
