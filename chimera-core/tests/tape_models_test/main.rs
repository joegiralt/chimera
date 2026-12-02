// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! TAPE's PING-PONG and SCRUB, and LOOP reversed (spec § 2 The models;
//! END before START, `tape_machines_test`). Precedent:
//! Digitakt II manual § Playback modes (REVERSE LOOP); Polyend Tracker
//! v1.5 § Instrument (ping-pong); Morphagene manual (Slide, Vari-Speed).

// TAPE's DSP as bank 1 builds it: under `bank2` the engine is the door's
// proxy (tape_proxy_test), and none of this links (private #811).
#![cfg(not(feature = "bank2"))]

#[path = "../common/mod.rs"]
mod common;

use chimera_core::dsp::tape_engine::TapeMachine;
use chimera_core::stream::units::SourceRate;
use core::mem::MaybeUninit;

use chimera_core::dsp::tape_engine::read::SourceView;
use chimera_core::dsp::tape_engine::{
    AIM_S, CLAMP_FADE_S, Direction, INC_MAX, MIN_PASS_SAMPLES, TapeEngine, TapeEngineParams,
    TapeModel, drag_s, loop_len,
};
use chimera_hal::BLOCK_SIZE;
use common::tape::{Mach, held_plain, held_transwave, sine};

mod costs;
mod floor;
mod ping_pong;
mod scrub_finger;
mod scrub_motion;

const SR: u32 = chimera_hal::SAMPLE_RATE;
/// The bills (spec § 5) the shortest-loop timings are held under.
const LOOP_BILL: f64 = 450.0;
const PING_PONG_BILL: f64 = 490.0;
const SCRUB_BILL: f64 = 480.0;
/// TRANSWAVE's (spec § 5): two heads; four in a level change's block.
const WAVE_BILL: f64 = 400.0;
const WAVE_CHANGE_BILL: f64 = 770.0;
const B: usize = BLOCK_SIZE;

fn fresh() -> TapeEngine {
    let mut slot = MaybeUninit::uninit();
    TapeEngine::init_in_place(&mut slot);
    // SAFETY: `init_in_place` wrote it whole.
    unsafe { slot.assume_init() }
}

/// `blocks` blocks of `e` under `p`, with each block's probe.
fn play(
    e: &mut TapeEngine,
    p: &TapeEngineParams,
    v: &SourceView<'_>,
    blocks: usize,
) -> (Vec<f32>, Vec<chimera_core::dsp::tape_engine::Probe>) {
    let (mut out, mut probes) = (Vec::new(), Vec::new());
    let mut b = [0.0; BLOCK_SIZE];
    for _ in 0..blocks {
        e.render(&mut b, p, v, SR);
        out.extend_from_slice(&b);
        probes.push(e.probe());
    }
    (out, probes)
}

fn max_step(x: &[f32]) -> f32 {
    x.windows(2).fold(0.0f32, |s, w| s.max((w[1] - w[0]).abs()))
}

/// The largest |sample|.
fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, y| m.max(y.abs()))
}

/// A full-scale sine's peak through PING-PONG's clamps: 1.05× it.
const PEAK_BOUND: f32 = 1.05;

/// The largest second difference: a corner, where a step is a click.
fn max_bend(x: &[f32]) -> f32 {
    x.windows(3)
        .fold(0.0f32, |s, w| s.max((w[2] - 2.0 * w[1] + w[0]).abs()))
}

/// The blocks where the probe head turned: its block-to-block move changed
/// sign.
fn turns(probes: &[chimera_core::dsp::tape_engine::Probe]) -> usize {
    let d: Vec<i64> = probes
        .windows(2)
        .map(|w| w[1].head as i64 - w[0].head as i64)
        .collect();
    d.windows(2).filter(|w| (w[0] > 0) != (w[1] > 0)).count()
}

/// The probe heads' block-to-block moves.
fn moves(probes: &[chimera_core::dsp::tape_engine::Probe]) -> Vec<i64> {
    probes
        .windows(2)
        .map(|w| w[1].head as i64 - w[0].head as i64)
        .collect()
}
