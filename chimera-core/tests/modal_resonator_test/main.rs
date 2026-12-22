// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Modal 2's resonators (spec 2026-09-29-modal-2-resonators § Tests).
#[path = "../common/mod.rs"]
mod common;

use chimera_core::addr::{BlockRef, ParamAddr};
use chimera_core::block::Block;
use chimera_core::block::ParamKind;
use chimera_core::dsp::modal::{
    BankModes, MODAL_SPECS, ModalEngine, ModalParams, ResonatorMode, damp_for, reads,
};
use chimera_core::dsp::note_to_freq;
use chimera_core::hw::Cost;
use chimera_core::modulation::ModState;
use chimera_core::params::{EngineType, ParamSnapshot};
use chimera_core::{MidiNote, Velocity};
use chimera_hal::BLOCK_SIZE;
use common::{
    Rig, SR, assert_stable_at, at_model_level, clicks, fundamental_hz, goertzel, octave_clear,
    play_modal, play_modal_at, play_modal_bare, rms_diff, routes,
};

mod bowed;
mod chords;
mod damp;
mod dispersion;
mod ensemble;
mod macros;
mod release;
mod restart;
mod tuning;

const MODES: [ResonatorMode; 4] = [
    ResonatorMode::String,
    ResonatorMode::Modal,
    ResonatorMode::Bowed,
    ResonatorMode::Sympathetic,
];

/// A bow's steady limit cycle wobbles a little between seconds; a
/// runaway grows far past this. Measured over whole periods
/// (`assert_stable_at`). Its render is deterministic (no noise).
const BOW_MARGIN: f32 = 1.005;

/// A strike's first blocks: the click detector skips them (F6).
const ATTACK_BLOCKS: usize = 8;

/// `play_voice` at `note`.
fn play_voice_at(
    note: u8,
    p: &ParamSnapshot,
    mods: &ModState,
    blocks: usize,
    plucks: &[usize],
) -> Vec<f32> {
    let mut rig = Rig::new(SR);
    let (note, vel) = (MidiNote::new(note).unwrap(), Velocity::new(100).unwrap());
    let mut out = Vec::with_capacity(blocks * BLOCK_SIZE);
    let mut block = [0.0; BLOCK_SIZE];
    for b in 0..blocks {
        if b == 0 || plucks.contains(&b) {
            rig.note_on(note, vel, p);
        }
        rig.render(&mut block, p, mods);
        out.extend_from_slice(&block);
    }
    at_model_level(out, p.modal().mode)
}

/// `p` through a voice: `note` at `vel`, held `on` blocks, then released
/// `off` blocks, `off_params` rendered from the note-off on.
fn play_released(
    p: &ParamSnapshot,
    off_params: &ParamSnapshot,
    (note, vel): (u8, u8),
    on: usize,
    off: usize,
) -> (Vec<f32>, Rig) {
    let mut rig = Rig::new(SR);
    let mods = ModState::new();
    rig.note_on(MidiNote::new(note).unwrap(), Velocity::new(vel).unwrap(), p);
    let mut out = Vec::with_capacity((on + off) * BLOCK_SIZE);
    let mut block = [0.0; BLOCK_SIZE];
    for b in 0..on + off {
        if b == on {
            rig.note_off();
        }
        rig.render(&mut block, if b < on { p } else { off_params }, &mods);
        out.extend_from_slice(&block);
    }
    (at_model_level(out, p.modal().mode), rig)
}

/// Samples each side of a note-off that `release_does_not_click` weighs.
const CUT_W: usize = 128;

/// RMS in dB of `out`'s 0.1 s from `at` s.
fn db_at(out: &[f32], at: f32) -> f32 {
    let i = (at * SR as f32) as usize;
    20.0 * common::rms(&out[i..i + SR as usize / 10]).log10()
}

/// The largest second difference past the first second: a step's size.
fn kink(out: &[f32]) -> f32 {
    out[SR as usize..]
        .windows(3)
        .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
        .fold(0.0, f32::max)
}

/// Bowed's tuning gate, cents: a bow's stick-slip moves its pitch a few
/// cents, as a real one's does (controller ruling, spec § 2 BOWED).
const BOW_CENTS: f64 = 5.0;

/// `f` in cents from `f0`.
fn cents(f: f64, f0: f32) -> f64 {
    1200.0 * (f / f0 as f64).log2()
}
