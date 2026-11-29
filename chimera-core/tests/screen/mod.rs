// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Screen test harness (UI refresh spec § Testing): an in-memory 240×320
//! RGB565 display, the named screens the goldens lock, and a hash.
//!
//! `SCREEN_DUMP=<dir>` writes every rendered case to `<dir>/<case>.ppm`
//! for eyeballing against the mockups (`magick x.ppm x.png`).

#![allow(
    dead_code,
    unused_imports,
    reason = "each test binary uses only some of these"
)]

use chimera_core::clock_plan::SiliconRev;
use chimera_core::dsp::filter::{FilterKind, FilterMode};
use chimera_core::dsp::tape_engine::read::{DESC_LEN, Descriptor, Shape};
use chimera_core::dsp::tape_engine::wave::frame_len;
use chimera_core::dsp::tape_engine::{Direction, Heads, SliceCode, TapeMachine, Way, fade_default};
use chimera_core::dsp::voice_fx::params::FxType;
use chimera_core::hw::{CPU_HZ_REV_V, SampleBudget};
use chimera_core::instrument::{AudioShared, Instrument, PartHeads};
use chimera_core::name::ProjectName;
use chimera_core::orbit::engine::OrbitEvent;
use chimera_core::orbit::runner::{OrbitRunner, OrbitView, orbit_buffer};
use chimera_core::params::EngineType;
use chimera_core::perf::load::AudioStats;
use chimera_core::preset::Sound;
use chimera_core::project::SlotId;
use chimera_core::project::{
    LoadLink, PartFrom, PartId, PartSource, Project, ProjectFile, ProjectNote, ProjectSource,
    ReplaceGuard, SaveTo, save_project,
};
use chimera_core::reset::ResetCause;
use chimera_core::scope::SCOPE_LEN;
use chimera_core::storage::twelve::pack12;
use chimera_core::storage::{Card, SystemSettings, SystemSync};
use chimera_core::storage::{SourceRef, TapeSource};
use chimera_core::triple::{Reader, TripleBuffer, Writer};
use chimera_core::ui::UiState;
use chimera_core::ui::animation::UiTick;
use chimera_core::ui::block_registry as reg;
use chimera_core::ui::browser::{HEAD, INIT_TYPES};
use chimera_core::ui::busy::{draw_busy, draw_toast};
use chimera_core::ui::hold::HOLD_MS;
use chimera_core::ui::perf::PerfStats;
use chimera_core::ui::settings::CardCx;
use chimera_hal::testkit::MemStore;
use chimera_hal::{ButtonId, ButtonState, ChimeraDisplay, Controls, Edges, EncoderId, Ms};
use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::pixelcolor::raw::{RawData, RawU16};
use embedded_graphics::prelude::*;

mod cases;
mod fb;
mod fixtures;
mod input;
#[cfg(feature = "midi-map")]
mod midi_map;
mod nav;
mod nodes;
mod rig;
mod shell;
mod shots;
// The children's items at their old paths; a binary that uses none of
// one child's items would otherwise warn.
pub use self::{
    cases::*, fb::*, fixtures::*, input::*, nav::*, nodes::*, rig::*, shell::*, shots::*,
};
#[cfg(feature = "midi-map")]
use midi_map::*;
