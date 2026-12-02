// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The VA MODEs past the first five (private #601–#605, private #613), one section each.
//! Levels are the morph's (÷ `VA_CHAIN_GAIN`) unless said.

#[path = "../common/mod.rs"]
mod common;

use core::mem::MaybeUninit;

use chimera_core::dsp::dc_blocker::DcBlocker;
use chimera_core::dsp::va::combine::{AM_KNEE, MAX_TRIM, am_reach};
use chimera_core::dsp::va::{VA_CHAIN_GAIN, VaEngine, VaMode, VaParams, fm_index, phase_depth};
use chimera_core::dsp::voice::DC_HZ;
use chimera_core::project::PartId;
use chimera_hal::BLOCK_SIZE;
use common::spectrum::{alias_db_lattice, fundamental, peak_hz};

const SR: u32 = chimera_hal::SAMPLE_RATE;
const B: usize = BLOCK_SIZE;
const C4: u8 = 60;
const A4: u8 = 69;
const C5: u8 = 72;
const C6: u8 = 84;
const GATE_BLOCKS: usize = ((1 << 12) + (1 << 15)) / B;
const PITCH_BLOCKS: usize = (1 << 17) / B;
const ANCHORS: [f32; 4] = [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0];
const SAW: f32 = 2.0 / 3.0;
const AT: usize = 20;

fn hz_of(note: u8) -> f32 {
    440.0 * 2f32.powf((note as f32 - 69.0) / 12.0)
}

fn with_engine<R>(f: impl FnOnce(&mut VaEngine) -> R) -> R {
    let mut slot = Box::new(MaybeUninit::<VaEngine>::uninit());
    f(VaEngine::init_in_place(&mut slot))
}

/// `blocks` blocks of `e`, `set` adjusting `p` before each; morph level.
fn run(
    e: &mut VaEngine,
    p: &mut VaParams,
    blocks: usize,
    mut set: impl FnMut(usize, &mut VaParams),
) -> Vec<f32> {
    let mut y = Vec::with_capacity(blocks * B);
    let mut out = [0.0f32; B];
    for b in 0..blocks {
        set(b, p);
        e.render(&mut out, p, SR);
        y.extend(out.iter().map(|v| v / VA_CHAIN_GAIN));
    }
    y
}

/// A fresh note on part 0, `prep` before its note-on.
fn take_with(
    prep: impl FnOnce(&mut VaEngine),
    note: u8,
    base: VaParams,
    blocks: usize,
    set: impl FnMut(usize, &mut VaParams),
) -> Vec<f32> {
    with_engine(|e| {
        let mut p = base;
        prep(e);
        e.hold();
        e.note_on(note, &p, PartId::new(0).unwrap(), SR);
        run(e, &mut p, blocks, set)
    })
}

fn held(note: u8, base: VaParams, blocks: usize) -> Vec<f32> {
    take_with(|_| {}, note, base, blocks, |_, _| {})
}

/// Sines, STAB 1, no sub, both in tune.
fn sine() -> VaParams {
    VaParams {
        wave: [0.0; 2],
        shape: [0.0; 2],
        stability: 1.0,
        sub: 0.0,
        fine: [0.0; 2],
        ..VaParams::default()
    }
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

/// The largest second difference from block 2 on.
fn d2(y: &[f32]) -> f64 {
    (2 * B..y.len())
        .map(|n| (f64::from(y[n]) - 2.0 * f64::from(y[n - 1]) + f64::from(y[n - 2])).abs())
        .fold(0.0, f64::max)
}

/// The click rule (`va_engine_test`): `(swept, limit)`.
fn click(swept: &[f32], held: &[Vec<f32>]) -> (f64, f64) {
    let h = held.iter().map(|y| d2(y)).fold(0.0, f64::max);
    (d2(swept), 1.5 * h + 1e-6)
}

// ---- LOOPFM (private #613) ----

use chimera_core::dsp::va::lbfm::{LEAN, PEAK, b0_cap, lbfm, render_loop, scale_of, target_b0};
use chimera_core::dsp::va::stability::WrapJitter;

mod am_mode;
mod fm_mode;
mod loopfm_mode;
mod max_mode;
mod phase_mode;
mod soft_sync_mode;
