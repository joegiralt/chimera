// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! TAPE's machines (spec § 2 Machines, ADR 0093, private #369): WALK (ONE, LOOP,
//! PING), TRON, STRETCH, TRANSWAVE, SCRUB; END before START plays
//! reversed; SLICE, WOW WARBLE, PIT's SNAP and SCRUB's jog. Precedent:
//! Elektron Digitakt II (machines; § Playback modes), Octatrack manual OS
//! 1.25 § Machines, Mellotron M400, CHOMPI (ideas only).

// TAPE's DSP as bank 1 builds it: under `bank2` the engine is the door's
// proxy (tape_proxy_test), and none of this links (private #811).
#![cfg(not(feature = "bank2"))]

#[path = "../common/mod.rs"]
mod common;

use chimera_core::dsp::tape_engine::{Tron, Way};
use core::mem::MaybeUninit;

use chimera_core::block::{Block, DiskCode, ParamId};
use chimera_core::dsp::tape_engine::TapeMachine;
use chimera_core::dsp::tape_engine::heads::{Dir, Window};
use chimera_core::dsp::tape_engine::machine::{MACHINES, defaults, machine};
use chimera_core::dsp::tape_engine::oneshot::{SLICE_NOTE_BASE, Slice, slice_bounds};
use chimera_core::dsp::tape_engine::params::hold;
use chimera_core::dsp::tape_engine::read::{DESC_LEN, Descriptor, Shape, SourceView};
use chimera_core::dsp::tape_engine::tron::{TRON_LEN_MAX_S, tron_len_s, tron_run_samples};
use chimera_core::dsp::tape_engine::warble::Warble;
use chimera_core::dsp::tape_engine::{
    CLAMP_FADE_S, Direction, END_RAMP, FADE_HOLD, MachineIndex, NOTE_ON_RAMP, Probe, StretchType,
    TapeEngine, TapeEngineParams, TapeModel, Wow, drag_s, fade_default, wave,
};
use chimera_core::params::{EngineType, PitchParams, Snap, musical_step};
use chimera_core::preset::Sound;
use chimera_core::storage::{MIGRATIONS, TRANSLATIONS, decode_block};
use chimera_core::ui::jog::Jog;
use chimera_core::{MidiNote, Velocity};
use chimera_hal::BLOCK_SIZE;
use common::rig::Rig;
use common::tape::{held_plain, held_transwave, saw_with_burst, sine};

mod codes;
mod oneshot_model;
mod table;
mod tron_model;
mod warble_runs;
mod windows;

const SR: u32 = chimera_hal::SAMPLE_RATE;
const B: usize = BLOCK_SIZE;
type P = TapeEngineParams;

fn fresh() -> TapeEngine {
    let mut slot = MaybeUninit::uninit();
    TapeEngine::init_in_place(&mut slot);
    // SAFETY: `init_in_place` wrote it whole.
    unsafe { slot.assume_init() }
}

/// `blocks` blocks of `e` under `p`, with each block's probe.
fn play(e: &mut TapeEngine, p: &P, v: &SourceView<'_>, blocks: usize) -> (Vec<f32>, Vec<Probe>) {
    let (mut out, mut probes) = (Vec::new(), Vec::new());
    let mut b = [0.0; B];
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

/// Samples until the engine went quiet for good: one past the last
/// non-zero sample.
fn sounding(out: &[f32]) -> usize {
    out.iter().rposition(|&y| y != 0.0).map_or(0, |i| i + 1)
}

/// A 48 kHz sine of `frames`, its period 100.7 frames.
fn sine_src(frames: u32) -> Vec<u8> {
    held_plain(&sine(48_000, 100.7, frames), 48_000)
}

/// A ramp from −0.9 to +0.9 over `frames` at 48 kHz.
fn ramp_src(frames: u32) -> Vec<u8> {
    let x: Vec<f32> = (0..frames)
        .map(|i| -0.9 + 1.8 * i as f32 / frames as f32)
        .collect();
    held_plain(&x, 48_000)
}
