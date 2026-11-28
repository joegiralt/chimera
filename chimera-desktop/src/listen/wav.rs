// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::SAMPLE_RATE;

/// The WAVs' ends fade over 10 ms, so a player stopping there never clicks.
const FADE: usize = 480;

/// `x` as a 48 kHz, 16-bit mono WAV, its end faded over `FADE`.
pub fn write_wav(path: &std::path::Path, x: &[f32]) -> Result<(), String> {
    write_wav_ch(path, x, 1)
}

/// `x`, interleaved stereo, as a 48 kHz, 16-bit stereo WAV, its end faded
/// over `FADE` frames.
pub fn write_wav_stereo(path: &std::path::Path, x: &[f32]) -> Result<(), String> {
    write_wav_ch(path, x, 2)
}

fn write_wav_ch(path: &std::path::Path, x: &[f32], channels: u16) -> Result<(), String> {
    let spec = hound::WavSpec {
        channels,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let err = |e: hound::Error| format!("{}: {e}", path.display());
    let mut w = hound::WavWriter::create(path, spec).map_err(err)?;
    for v in wav_samples(x, channels) {
        w.write_sample(v).map_err(err)?;
    }
    w.finalize().map_err(err)
}

/// `x`'s samples as `write_wav_ch` writes them: the end faded over `FADE`
/// frames of `channels`, clamped, 16-bit.
pub fn wav_samples(x: &[f32], channels: u16) -> impl Iterator<Item = i16> + '_ {
    let (n, ch) = (x.len(), channels as usize);
    x.iter().enumerate().map(move |(i, &s)| {
        let fade = ((n - i).div_ceil(ch) as f32 / FADE as f32).min(1.0);
        (chimera_core::dsp::clampf(s * fade, -1.0, 1.0) * 32_767.0).round() as i16
    })
}

/// Ungated BS.1770 loudness of an interleaved stereo run at 48 kHz, as
/// `chimera-core`'s level tests take it (ADR 0063): the K-weighting's
/// shelf and high-pass, then −0.691 + 10·log10 of the sides' mean squares
/// summed.
pub fn lufs(x: &[f32]) -> f32 {
    let biquad = |b: [f64; 3], a: [f64; 2], s: &[f64]| -> Vec<f64> {
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        s.iter()
            .map(|&x0| {
                let y = b[0] * x0 + b[1] * x1 + b[2] * x2 - a[0] * y1 - a[1] * y2;
                (x2, x1, y2, y1) = (x1, x0, y1, y);
                y
            })
            .collect()
    };
    let k = |s: Vec<f64>| {
        let s = biquad(
            [
                1.535_124_859_586_97,
                -2.691_696_189_406_38,
                1.198_392_810_852_85,
            ],
            [-1.690_659_293_182_41, 0.732_480_774_215_85],
            &s,
        );
        biquad(
            [1.0, -2.0, 1.0],
            [-1.990_047_454_833_98, 0.990_072_250_366_21],
            &s,
        )
    };
    let ms = |s: Vec<f64>| s.iter().map(|v| v * v).sum::<f64>() / s.len().max(1) as f64;
    let l = k(x.iter().step_by(2).map(|&v| v as f64).collect());
    let r = k(x.iter().skip(1).step_by(2).map(|&v| v as f64).collect());
    (-0.691 + 10.0 * (ms(l) + ms(r)).max(1e-20).log10()) as f32
}
