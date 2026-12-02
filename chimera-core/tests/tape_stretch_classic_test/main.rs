// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! TAPE STRETCH CLASSIC (ADR 0204; spec § 2 STRETCH, Why period-locking): two grains read
//! at the note's pitch, spliced every D-TIME/2 under one complementary fade
//! while a time pointer runs at MOTION's speed. Precedent: Akai S950
//! Operator's Manual p. 32 (TIMESTRETCH, D-TIME, MONO and POLY); the JUCE
//! forum's Akai-style two-grain stretch (2024).

// TAPE's DSP as bank 1 builds it: under `bank2` the engine is the door's
// proxy (tape_proxy_test), and none of this links (private #811).
#![cfg(not(feature = "bank2"))]

#[path = "../common/mod.rs"]
mod common;

use core::mem::MaybeUninit;

use chimera_core::dsp::tape_engine::TapeMachine;
use chimera_core::dsp::tape_engine::read::{Pos, SourceView};
use chimera_core::dsp::tape_engine::stretch::{
    GrainClock, HALF_SPEED, WRAP_SAMPLES, d_time_s, lock, locks, time_speed,
};
use chimera_core::dsp::tape_engine::{
    INC_MAX, MIN_PASS_SAMPLES, NOTE_ON_RAMP, Probe, StretchType, TapeEngine, TapeEngineParams,
};
use chimera_hal::BLOCK_SIZE;
use common::XorShift;
use common::tape::{held_plain, sine};

mod costs;
mod events;
mod peaks;
mod pitch;
mod splice_clicks;
mod time;
mod wraps;

const SR: u32 = chimera_hal::SAMPLE_RATE;
const B: usize = BLOCK_SIZE;
/// The sines' period, frames: not a whole number, as a real source's isn't.
const P: f32 = 109.3;

fn fresh() -> TapeEngine {
    let mut slot = MaybeUninit::uninit();
    TapeEngine::init_in_place(&mut slot);
    // SAFETY: `init_in_place` wrote it whole.
    unsafe { slot.assume_init() }
}

fn stretch(kind: StretchType, period: f32) -> TapeEngineParams {
    TapeEngineParams {
        machine: TapeMachine::Stretch,
        kind,
        period,
        ..TapeEngineParams::default()
    }
}

/// `blocks` blocks of `e`, `p(block)` each, with each block's probe and
/// grain clock.
fn run(
    e: &mut TapeEngine,
    p: &dyn Fn(usize) -> TapeEngineParams,
    v: &SourceView<'_>,
    blocks: usize,
) -> (Vec<f32>, Vec<Probe>, Vec<GrainClock>) {
    let (mut out, mut probes, mut clocks) = (Vec::new(), Vec::new(), Vec::new());
    let mut b = [0.0; B];
    for n in 0..blocks {
        e.render(&mut b, &p(n), v, SR);
        out.extend_from_slice(&b);
        probes.push(e.probe());
        clocks.push(e.grain());
    }
    (out, probes, clocks)
}

/// A note of `p(block)` on a fresh engine at `pitch(block)` cents.
fn note(
    p: &dyn Fn(usize) -> TapeEngineParams,
    pitch: &dyn Fn(usize) -> f32,
    v: &SourceView<'_>,
    blocks: usize,
) -> Vec<f32> {
    let mut e = fresh();
    e.set_pitch(pitch(0));
    e.note_on(60, &p(0), v, SR);
    let mut out = Vec::new();
    let mut b = [0.0; B];
    for n in 0..blocks {
        e.set_pitch(pitch(n));
        e.render(&mut b, &p(n), v, SR);
        out.extend_from_slice(&b);
    }
    out
}

fn max_step(x: &[f32]) -> f32 {
    x.windows(2).fold(0.0f32, |s, w| s.max((w[1] - w[0]).abs()))
}

fn max_bend(x: &[f32]) -> f32 {
    x.windows(3)
        .fold(0.0f32, |s, w| s.max((w[2] - 2.0 * w[1] + w[0]).abs()))
}

/// Rising zero crossings, linearly interpolated: the frequency over `x`.
fn zero_cross_hz(x: &[f32]) -> f64 {
    let mut t = Vec::new();
    for i in 1..x.len() {
        let (a, b) = (x[i - 1] as f64, x[i] as f64);
        if a < 0.0 && b >= 0.0 {
            t.push((i - 1) as f64 + a / (a - b));
        }
    }
    (t.len() - 1) as f64 / (t[t.len() - 1] - t[0]) * SR as f64
}

/// The samples where the clock spliced, from each block's clock: the fade
/// restarted (`pos` fell), `pos` samples before the block's end; with the
/// length the new fade latched.
fn splices(clocks: &[GrainClock]) -> Vec<(usize, u32)> {
    let mut at = Vec::new();
    for (n, w) in clocks.windows(2).enumerate() {
        if w[1].pos < w[0].pos + B as u32 {
            at.push(((n + 2) * B - w[1].pos as usize, w[1].len));
        }
    }
    at
}

/// The held source read straight at `inc` 1, from each quarter frame: its
/// own worst step and bend, 12-bit grain and interpolation included.
fn own(v: &SourceView<'_>) -> (f32, f32) {
    [0.0, 0.25, 0.5, 0.75]
        .map(|f| {
            let x: Vec<f32> = (0..v.frames() - 3)
                .map(|i| v.read(Pos::from_f32(i as f32 + f)))
                .collect();
            (max_step(&x), max_bend(&x))
        })
        .into_iter()
        .fold((0.0f32, 0.0f32), |a, b| (a.0.max(b.0), a.1.max(b.1)))
}
