// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The parameter sweep's rig (`param_sweep_test.rs`): the real `Instrument`,
//! `FxBus` and `DacBlocks` as the desktop drives them, every parameter the
//! registry lists set through `Block::set` as the UI sets it, and each DAC
//! pair measured apart, not summed as the desktop's speakers hear them.

use chimera_core::addr::{BlockRead, BlockRef, Blocks, ParamAddr};
use chimera_core::block::{ParamId, ParamKind, ParamSpec};
use chimera_core::dsp::algo::params::AlgoParams;
use chimera_core::dsp::chorus::ChorusParams;
use chimera_core::dsp::comp::CompParams;
use chimera_core::dsp::delay::DelayParams;
use chimera_core::dsp::fx_bus::{FxBus, FxParams};
use chimera_core::dsp::limiter::{CEILING, OUTPUT_GAIN};
use chimera_core::dsp::modal::{ModalParams, ResonatorMode, reads};
use chimera_core::dsp::reverb::ReverbParams;
use chimera_core::dsp::voice::Voice;
use chimera_core::dsp::voice_fx::params::{FxType, VoiceFxParams};
use chimera_core::hw::{CPU_HZ_REV_V, DAC_PAIRS, SampleBudget};
use chimera_core::instrument::{AudioShared, DacBlocks, Instrument};
use chimera_core::modulation::{ModSource, VCA};
use chimera_core::note_queue::{NoteEvent, NoteKind};
use chimera_core::orbit::RingIdx;
use chimera_core::orbit::ring::Harmony;
use chimera_core::params::{EngineType, FilterParams, OutParams};
use chimera_core::part::PartParams;
use chimera_core::preset::{Performance, Sound};
use chimera_core::project::PartId;
use chimera_core::scope::ScopeWriter;
use chimera_core::{MidiChannel, MidiNote, Velocity};
use chimera_hal::BLOCK_SIZE;
use std::ops::Range;

mod bench;
mod judges;
mod levels;
mod listing;
mod loudness;
mod script;
mod sounds;
// The children's `super::rms` and `super::scope_writer`, common's own.
use super::{rms, scope_writer};
// The children's items at their old paths; a binary that uses none of
// one child's items would otherwise warn.
#[allow(unused_imports)]
pub use self::{bench::*, judges::*, levels::*, listing::*, loudness::*, script::*, sounds::*};

/// Blocks per second at 48 kHz.
pub const BPS: usize = 750;
/// Held RMS under this (−100 dBFS) on a pair is silence: the Part is not there.
pub const SILENT_RMS: f32 = 1e-5;
/// A pair no Part plays and no FX return reaches carries nothing at all.
pub const LEAK_PEAK: f32 = 1e-7;
/// DC over a whole case, per side, post limiter: −46 dBFS.
pub const DC_MAX: f32 = 0.005;
/// Blocks after a note-on before DC is judged, 0.3 s: past the attack. A
/// note's start-up transient, the voice's 5 Hz blocker settling (3τ, 95 ms)
/// and a bowed string's static deflection settling (a C3 bow's 12 periods),
/// is not a held note's DC.
pub const DC_FROM: usize = 225;
/// A click: a jump's second difference over `CLICK_RATIO` × the larger of
/// the steady states either side of it, and over `CLICK_FLOOR`.
pub const CLICK_RATIO: f32 = 4.0;
pub const CLICK_FLOOR: f32 = 0.02;
