// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A source as TAPE holds it, to hear before it is sent: the 12-bit
//! samples themselves, ±1. A plain source plays at its own rate; a
//! transwave's frames (each its top level's one cycle) are swept, first to
//! last, at 220 Hz over two seconds at 48 kHz, as the WAVE machine scans.

use chimera_core::dsp::tape_engine::read::Shape;
use chimera_core::dsp::tape_engine::wave::{frame_len, nominal_top, stored_log2};
use chimera_core::storage::SourceHead;
use chimera_core::storage::twelve::unpack12;

/// The preview's samples and the rate they play at.
pub struct Preview {
    pub samples: Vec<f32>,
    pub rate: u32,
}

const SWEEP_RATE: u32 = 48_000;
const SWEEP_HZ: f32 = 220.0;
const SWEEP_SAMPLES: usize = 2 * SWEEP_RATE as usize;
/// The stored tops a transwave may have (`--top`).
const TOPS: [u32; 2] = [512, 1_024];

/// `packed`, `head`'s samples, decoded.
fn decoded(head: &SourceHead, packed: &[u8]) -> Vec<f32> {
    let frames = head.sref.frames as usize;
    let mut out = Vec::with_capacity(frames);
    for pair in 0..packed.len() / 3 {
        let (even, odd) = unpack12(packed, pair);
        out.push(f32::from(even) / 2048.0);
        out.push(f32::from(odd) / 2048.0);
    }
    out.truncate(frames);
    out
}

pub fn preview(head: &SourceHead, packed: &[u8]) -> Preview {
    let samples = decoded(head, packed);
    match head.shape {
        Shape::Transwave => Preview {
            samples: sweep(&samples, head.count),
            rate: SWEEP_RATE,
        },
        Shape::Plain | Shape::ZoneSet => Preview {
            samples,
            rate: u32::from(head.sref.rate),
        },
    }
}

/// The frames' top cycles, `count` of them laid `frame_len` apart, read at
/// `SWEEP_HZ` with the scan moving evenly from the first to the last.
fn sweep(samples: &[f32], count: u8) -> Vec<f32> {
    let count = usize::from(count.max(1));
    let per_frame = samples.len() / count;
    let Some(top) = TOPS
        .into_iter()
        .find(|&stored| frame_len(stored) as usize == per_frame)
    else {
        return Vec::new();
    };
    let cycle = 1usize << stored_log2(nominal_top(top).trailing_zeros());
    let frame = |idx: usize| &samples[idx * per_frame..idx * per_frame + cycle];
    let read = |wave: &[f32], phase: f32| {
        let at = phase * cycle as f32;
        let lower = at as usize % cycle;
        let upper = (lower + 1) % cycle;
        let frac = at - at.floor();
        wave[lower] + (wave[upper] - wave[lower]) * frac
    };
    let step = SWEEP_HZ / SWEEP_RATE as f32;
    let mut phase = 0.0f32;
    (0..SWEEP_SAMPLES)
        .map(|idx| {
            let scan = idx as f32 / SWEEP_SAMPLES as f32 * (count - 1) as f32;
            let first = (scan as usize).min(count - 1);
            let next = (first + 1).min(count - 1);
            let blend = scan - first as f32;
            let out = read(frame(first), phase) * (1.0 - blend) + read(frame(next), phase) * blend;
            phase = (phase + step).fract();
            out
        })
        .collect()
}
