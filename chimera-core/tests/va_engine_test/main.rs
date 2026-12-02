// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `VaEngine`: two oscillators, the operator, the sub, the MODE duck and
//! STABILITY (spec § Oscillator, § Combine, § Stability, § Testing).
//! Levels are the morph's (÷ `VA_CHAIN_GAIN`) unless said.

#[path = "../common/mod.rs"]
mod common;

use core::mem::MaybeUninit;

use chimera_core::dsp::ease::{at, step_of};
use chimera_core::dsp::va::combine::with_sub;
use chimera_core::dsp::va::osc::{Morph, NO_WRAP, Ramps, Unit, VarOsc, ZEROS, wave_at};
use chimera_core::dsp::va::stability::WrapJitter;
use chimera_core::dsp::va::{VA_CHAIN_GAIN, VaEngine, VaMode, VaParams};
use chimera_core::hw::Cost;
use chimera_core::project::PartId;
use chimera_core::voice_alloc::VoiceIdx;
use chimera_hal::BLOCK_SIZE;
use common::spectrum::{alias_db, alias_db_lattice, peak_hz, tri_reference};

mod audible;
mod knob_sweeps;
mod mode_pairs;
mod notes;
mod runs;
mod scrolls;
mod tuning;
mod wave_tracking;

const SR: u32 = chimera_hal::SAMPLE_RATE;
const B: usize = BLOCK_SIZE;
const A3: u8 = 57;
const A4: u8 = 69;
const C2: u8 = 36;
const C5: u8 = 72;
const C6: u8 = 84;
const C7: u8 = 96;
const GATE_BLOCKS: usize = ((1 << 12) + (1 << 15)) / B;
const GRID: [f32; 7] = [0.0, 1.0 / 6.0, 1.0 / 3.0, 0.5, 2.0 / 3.0, 5.0 / 6.0, 1.0];
const ANCHORS: [f32; 4] = [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0];
/// A sweep: held, 100 ms of blocks, held.
const PRE: usize = 10;
const SWEEP: usize = 75;
const SWEEP_LEN: usize = PRE + SWEEP + 20;

fn hz_of(note: u8, cents: f32) -> f32 {
    440.0 * 2f32.powf((note as f32 - 69.0 + cents / 100.0) / 12.0)
}

fn part(n: u8) -> PartId {
    PartId::new(n).unwrap()
}

/// A fresh engine on (part 0, voice 0).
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

/// A fresh engine's note: `set(0, ..)` before its note-on, then each block.
fn take_on(
    who: (u8, usize),
    prep: impl FnOnce(&mut VaEngine),
    note: u8,
    base: VaParams,
    blocks: usize,
    mut set: impl FnMut(usize, &mut VaParams),
) -> Vec<f32> {
    with_engine(|e| {
        e.place(VoiceIdx::ALL[who.1]);
        prep(e);
        let mut p = base;
        set(0, &mut p);
        e.hold();
        e.note_on(note, &p, part(who.0), SR);
        run(e, &mut p, blocks, set)
    })
}

fn take(
    note: u8,
    base: VaParams,
    blocks: usize,
    set: impl FnMut(usize, &mut VaParams),
) -> Vec<f32> {
    take_on((0, 0), |_| {}, note, base, blocks, set)
}

fn held(note: u8, base: VaParams, blocks: usize) -> Vec<f32> {
    take(note, base, blocks, |_, _| {})
}

/// The click rule's render: sines, STAB 1, no sub, OSC 2 in tune.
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

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

/// The largest second difference from block 2 on.
fn d2(y: &[f32]) -> f64 {
    (2 * B..y.len())
        .map(|n| (f64::from(y[n]) - 2.0 * f64::from(y[n - 1]) + f64::from(y[n - 2])).abs())
        .fold(0.0, f64::max)
}

/// The click rule: `(swept, limit)`.
fn click(swept: &[f32], held: &[Vec<f32>]) -> (f64, f64) {
    let h = held.iter().map(|y| d2(y)).fold(0.0, f64::max);
    (d2(swept), 1.5 * h + 1e-6)
}

/// The knob's value at block `b` of a sweep from `v0` to `v1`.
fn ramp_at(b: usize, v0: f32, v1: f32) -> f32 {
    let t = ((b + 1).saturating_sub(PRE) as f32 / SWEEP as f32).min(1.0);
    v0 + (v1 - v0) * t
}

/// A knob swept `v0` → `v1` and held at 0, ¼, ½, ¾ and 1 of the way.
fn sweep(
    note: u8,
    base: VaParams,
    knob: fn(&mut VaParams, f32),
    (v0, v1): (f32, f32),
) -> (Vec<f32>, Vec<Vec<f32>>) {
    let swept = take(note, base, SWEEP_LEN, |b, p| knob(p, ramp_at(b, v0, v1)));
    let held = [0.0, 0.25, 0.5, 0.75, 1.0]
        .iter()
        .map(|q| take(note, base, SWEEP_LEN, |_, p| knob(p, v0 + (v1 - v0) * q)))
        .collect();
    (swept, held)
}

type Set = fn(&mut VaParams, f32);

/// A pair's tuning: OSC 2 a fifth up with SYNC or SOFT SYNC in it, else +6 cents.
fn pair_base(m0: VaMode, m1: VaMode) -> VaParams {
    if [m0, m1]
        .iter()
        .any(|m| matches!(m, VaMode::Sync | VaMode::SoftSync))
    {
        VaParams {
            coarse: [0, 7],
            ..sine()
        }
    } else {
        VaParams {
            fine: [0.0, 6.0],
            ..sine()
        }
    }
}

/// The MIX/SYNC/RING matrix, XOR → BITS (the same duck; one pair
/// closes the matrix at the cost of a constant), and FM in and out (its
/// read phase settles onto the clock at the swap).
const PAIRS: [(VaMode, VaMode); 24] = [
    (VaMode::Mix, VaMode::Sync),
    (VaMode::Mix, VaMode::Ring),
    (VaMode::Sync, VaMode::Mix),
    (VaMode::Sync, VaMode::Ring),
    (VaMode::Ring, VaMode::Mix),
    (VaMode::Ring, VaMode::Sync),
    (VaMode::Xor, VaMode::Bits),
    (VaMode::Mix, VaMode::Fm),
    (VaMode::Fm, VaMode::Mix),
    (VaMode::Sync, VaMode::Fm),
    (VaMode::Fm, VaMode::Ring),
    (VaMode::Mix, VaMode::LoopFm),
    (VaMode::LoopFm, VaMode::Fm),
    (VaMode::Sync, VaMode::LoopFm),
    (VaMode::Mix, VaMode::Am),
    (VaMode::Am, VaMode::Ring),
    (VaMode::Mix, VaMode::Max),
    (VaMode::Max, VaMode::Sync),
    (VaMode::Sync, VaMode::SoftSync),
    (VaMode::SoftSync, VaMode::Mix),
    (VaMode::Fm, VaMode::SoftSync),
    (VaMode::Mix, VaMode::Phase),
    (VaMode::Phase, VaMode::Fm),
    (VaMode::Fm, VaMode::Phase),
];
const AT: usize = 20;
