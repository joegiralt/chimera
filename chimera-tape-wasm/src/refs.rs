// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The reference set the editor's TAPE import is held to: WAVs made from
//! nothing (sines, saws, noise: no recording), each with the flags and the
//! frames the editor converts it with. `tape-refs` writes them;
//! `just editor-tape-refs` makes each case's `.SRC` with `chimera-import
//! tape` itself, from `cli/<case>.wav` (those frames alone).

use std::f32::consts::TAU;
use std::io::Cursor;
use std::ops::Range;

use hound::{SampleFormat, WavSpec, WavWriter};

/// One reference: its WAV and what the editor asks of it.
pub struct Case {
    pub name: &'static str,
    rate: u32,
    channels: u16,
    bits: u16,
    seconds: f32,
    /// The editor's frames, as fractions of the take; `None` is all of it.
    trim: Option<(f32, f32)>,
    pub flags: &'static [&'static str],
    /// Sample `idx` of channel `channel`, ±1.
    voice: fn(usize, u16, u32) -> f32,
}

fn decay(idx: usize, rate: u32, per_second: f32) -> f32 {
    (-(idx as f32) / rate as f32 * per_second).exp()
}

fn sine(idx: usize, _: u16, rate: u32) -> f32 {
    0.8 * (TAU * 220.0 * idx as f32 / rate as f32).sin() * decay(idx, rate, 3.0)
}

fn saw(phase: f32) -> f32 {
    2.0 * (phase - phase.floor()) - 1.0
}

/// A C major triad of saws, the right channel a little sharp.
fn chord(idx: usize, channel: u16, rate: u32) -> f32 {
    let time = idx as f32 / rate as f32;
    let notes: [f32; 3] = match channel {
        0 => [130.81, 164.81, 196.0],
        _ => [131.2, 165.3, 196.4],
    };
    notes.iter().map(|hz| saw(hz * time)).sum::<f32>() / 4.0 * decay(idx, rate, 3.0)
}

/// A fixed hash's white noise, ±1.
fn white(idx: usize, channel: u16) -> f32 {
    let mut state = (idx as u64)
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407 + u64::from(channel));
    state ^= state >> 33;
    (state % 65_536) as f32 / 32_768.0 - 1.0
}

/// White noise under a fast decay: a hat.
fn hat(idx: usize, channel: u16, rate: u32) -> f32 {
    0.7 * white(idx, channel) * decay(idx, rate, 12.0)
}

/// A 100 Hz wave whose harmonics open as it plays: a transwave's take.
fn morph(idx: usize, _: u16, rate: u32) -> f32 {
    let time = idx as f32 / rate as f32;
    let open = (time * 2.0).min(1.0);
    (1..12)
        .map(|harmonic| {
            let order = harmonic as f32;
            (TAU * 100.0 * order * time).sin() / order * open.powf(order / 4.0)
        })
        .sum::<f32>()
        * 0.4
}

/// A drone that glides, with noise under it: long enough that the
/// resampler's rounding shows.
fn drone(idx: usize, channel: u16, rate: u32) -> f32 {
    let time = idx as f32 / rate as f32;
    0.4 * (TAU * 110.0 * time).sin()
        + 0.3 * (TAU * 333.3 * time * (1.0 + time / 8.0)).sin()
        + 0.05 * white(idx, channel)
}

pub const CASES: &[Case] = &[
    Case {
        name: "sine16m48",
        rate: 48_000,
        channels: 1,
        bits: 16,
        seconds: 0.5,
        trim: None,
        flags: &["--rate", "24k"],
        voice: sine,
    },
    Case {
        name: "chord24s44",
        rate: 44_100,
        channels: 2,
        bits: 24,
        seconds: 0.4,
        trim: None,
        flags: &["--rate", "32k", "--name", "CHORD STAB"],
        voice: chord,
    },
    Case {
        name: "hat16m22",
        rate: 22_050,
        channels: 1,
        bits: 16,
        seconds: 0.3,
        trim: None,
        flags: &["--rate", "12k"],
        voice: hat,
    },
    Case {
        name: "trim16s48",
        rate: 48_000,
        channels: 2,
        bits: 16,
        seconds: 1.0,
        trim: Some((0.25, 0.7)),
        flags: &["--rate", "16k", "--name", "TRIMMED"],
        voice: chord,
    },
    Case {
        name: "low24m96",
        rate: 96_000,
        channels: 1,
        bits: 24,
        seconds: 0.3,
        trim: None,
        flags: &["--rate", "8k", "--root", "A3"],
        voice: sine,
    },
    Case {
        name: "right16s48",
        rate: 48_000,
        channels: 2,
        bits: 16,
        seconds: 0.3,
        trim: None,
        flags: &["--rate", "48k", "--channel", "R"],
        voice: chord,
    },
    Case {
        name: "drone16s44",
        rate: 44_100,
        channels: 2,
        bits: 16,
        seconds: 1.5,
        trim: None,
        flags: &["--rate", "24k"],
        voice: drone,
    },
    Case {
        name: "wave16m48",
        rate: 48_000,
        channels: 1,
        bits: 16,
        seconds: 0.5,
        trim: None,
        flags: &["--transwave", "480", "--frames", "8"],
        voice: morph,
    },
    Case {
        name: "wide16m48",
        rate: 48_000,
        channels: 1,
        bits: 16,
        seconds: 0.5,
        trim: None,
        flags: &[
            "--transwave",
            "480",
            "--frames",
            "4",
            "--top",
            "1024",
            "--name",
            "WIDE",
        ],
        voice: morph,
    },
];

impl Case {
    fn total(&self) -> usize {
        (self.rate as f32 * self.seconds) as usize
    }

    /// The input frames the editor converts.
    pub fn frames(&self) -> Range<usize> {
        let total = self.total();
        match self.trim {
            None => 0..total,
            Some((from, to)) => (from * total as f32) as usize..(to * total as f32) as usize,
        }
    }

    /// Frames `frames` of the take, as a WAV.
    pub fn wav_of(&self, frames: Range<usize>) -> Result<Vec<u8>, hound::Error> {
        let spec = WavSpec {
            channels: self.channels,
            sample_rate: self.rate,
            bits_per_sample: self.bits,
            sample_format: SampleFormat::Int,
        };
        let mut out = Cursor::new(Vec::new());
        let mut wav = WavWriter::new(&mut out, spec)?;
        let full = ((1u32 << (self.bits - 1)) - 1) as f32;
        for idx in frames {
            for channel in 0..self.channels {
                wav.write_sample(((self.voice)(idx, channel, self.rate) * full).round() as i32)?;
            }
        }
        wav.finalize()?;
        Ok(out.into_inner())
    }

    /// The whole take: what the editor reads.
    pub fn take(&self) -> Result<Vec<u8>, hound::Error> {
        self.wav_of(0..self.total())
    }

    /// The editor's frames alone: what `chimera-import tape` reads.
    pub fn cut(&self) -> Result<Vec<u8>, hound::Error> {
        self.wav_of(self.frames())
    }

    /// `cases.txt`'s line: `<case> <from> <to> <flags, | between>`.
    pub fn line(&self) -> String {
        let frames = self.frames();
        format!(
            "{} {} {} {}",
            self.name,
            frames.start,
            frames.end,
            self.flags.join("|")
        )
    }
}
