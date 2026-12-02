// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The filter types' DSP (spec § Tests).

#[path = "../common/mod.rs"]
mod common;

use chimera_core::block::{Block, DiskCode};
use chimera_core::dsp::filter::clean::{clean_k, clean_k2, trim};
use chimera_core::dsp::filter::coef::{g_of, tan_accurate};
use chimera_core::dsp::filter::dirty::{
    DIRTY_STATE, DIRTY_TRIM_BP2, DIRTY_TRIM_HP2, DIRTY_TRIM_LP2, dirty_f, dirty_f_bound,
    dirty_f_raw, dirty_q, dirty_trim,
};
use chimera_core::dsp::filter::{
    Clean, Dirty, Filter, FilterKind, FilterMode, FilterMods, K2040Voice, routed_cutoff,
};
use chimera_core::modulation::ModState;
use chimera_core::params::{EngineType, FILTER_SPECS, FilterParams, ParamSnapshot};
use chimera_core::{MidiNote, Velocity};
use chimera_hal::BLOCK_SIZE;
use common::Rig;
use common::codec_util::{decode, encode, filter_payload, sound_file};
use common::filter_ref::{
    OSC_BAND_DB, clean_ref, fft, g_track, grid_input, mag_db, open_top_ref, open_u, ramp_track,
    rms_db, trim_ref,
};

mod clean_svf;
mod codes;
mod dirty_svf;
mod responses;
mod voices;

const SR: u32 = chimera_hal::SAMPLE_RATE;
const FS: f32 = SR as f32;

/// The filter's `tan` before CLEAN (private #57), the baseline `tan_accurate`
/// must beat: a 5th-order Taylor series.
fn fast_tan(x: f32) -> f32 {
    let x2 = x * x;
    x * (1.0 + x2 * (1.0 / 3.0 + x2 * (2.0 / 15.0)))
}

/// A saw at 0.8 of full scale, 1/218 a sample.
fn saw(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| 0.8 * ((i % 218) as f32 / 109.0 - 1.0))
        .collect()
}

/// The modes that self-oscillate: all but NOTCH2 (PHASER), which never
/// will (spec § CLEAN's DSP).
const OSC_MODES: [FilterMode; 7] = [
    FilterMode::Lp6,
    FilterMode::Lp12,
    FilterMode::Lp24,
    FilterMode::Bp12,
    FilterMode::Bp24,
    FilterMode::Hp24,
    FilterMode::Notch,
];

/// `n` samples of `mode` at a held `fc` and RES, fed `x(i)`.
fn render(mode: FilterMode, fc: f32, res: f32, n: usize, x: impl Fn(usize) -> f32) -> Vec<f32> {
    let mut p = FilterParams::default();
    assert!(p.set_mode(mode));
    (p.cutoff, p.resonance) = (fc, res);
    let mut f = Clean::new();
    let mut out = Vec::with_capacity(n);
    for b in 0..n.div_ceil(BLOCK_SIZE) {
        let mut buf: [f32; BLOCK_SIZE] = core::array::from_fn(|i| x(b * BLOCK_SIZE + i));
        f.process(&mut buf, &p, SR, &FilterMods::NONE);
        out.extend_from_slice(&buf);
    }
    out.truncate(n);
    out
}

fn impulse(i: usize) -> f32 {
    if i == 0 { 1.0 } else { 0.0 }
}

/// The pitch of `x`, Hz, from its upward zero crossings, interpolated.
fn pitch(x: &[f32]) -> f64 {
    let ups: Vec<f64> = x
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
        .map(|(i, w)| i as f64 + f64::from(w[0] / (w[0] - w[1])))
        .collect();
    assert!(ups.len() > 10, "no oscillation: {} crossings", ups.len());
    f64::from(FS) * (ups.len() - 1) as f64 / (ups[ups.len() - 1] - ups[0])
}

fn cents(f: f64, want: f64) -> f64 {
    1200.0 * (f / want).log2()
}

// DIRTY, the Chamberlin SVF at ×2 (spec § 4, plan Task 9).

/// DIRTY in `mode` at a held setting.
fn dirty(mode: FilterMode, fc: f32, res: f32) -> FilterParams {
    let mut p = FilterParams::default();
    p.set_kind(FilterKind::Dirty);
    assert!(p.set_mode(mode), "{mode:?}");
    (p.cutoff, p.resonance) = (fc, res);
    p
}

/// `n` samples through a fresh `Filter` at `p`, fed `x(i)`: any TYPE.
fn render_filter(p: &FilterParams, n: usize, x: impl Fn(usize) -> f32) -> Vec<f32> {
    let mut f = Filter::new();
    let mut out = Vec::with_capacity(n);
    for b in 0..n.div_ceil(BLOCK_SIZE) {
        let mut buf: [f32; BLOCK_SIZE] = core::array::from_fn(|i| x(b * BLOCK_SIZE + i));
        f.process(&mut buf, p, SR, &FilterMods::NONE);
        out.extend_from_slice(&buf);
    }
    out.truncate(n);
    out
}

const DIRTY_MODES: [FilterMode; 4] = [
    FilterMode::Lp12,
    FilterMode::Bp12,
    FilterMode::Hp12,
    FilterMode::Notch,
];
