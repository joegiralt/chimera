// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! TAPE's pages (spec § 3, ADR 0093, TAPE Task 15, ADR 0178): the chain
//! SRC · DECK · DRV · FLT · AMP · MOD opening on DECK, DECK holding MODEL
//! and every knob that moves the machine's glyph, the model page the rest
//! and TAPE, AGE and WOW, and `tape_engine::reads` dimming what a machine
//! ignores. Precedent: the
//! Digitakt II's machines, each its own labelled page.

// It plays TAPE's DSP as bank 1 builds it: under `bank2` the engine is
// the door's proxy (tape_proxy_test), and that doesn't link (private #1018).
#![cfg(not(feature = "bank2"))]

#[path = "../common/mod.rs"]
mod common;
#[path = "../screen/mod.rs"]
mod screen;

use chimera_core::dsp::tape_engine::{Tron, Way};
use core::mem::MaybeUninit;

use chimera_core::addr::{BlockRef, ParamAddr};
use chimera_core::block::{Block, ParamId, ParamKind};
use chimera_core::dsp::tape_engine::machine::{MACHINES, machine};
use chimera_core::dsp::tape_engine::read::SourceView;
use chimera_core::dsp::tape_engine::{
    DIRECTION_NAMES, Direction, MODEL_NAMES, StretchType, TAPE_ENGINE_SPECS, TapeEngine,
    TapeEngineParams, TapeMachine, TapeModel, reads,
};
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;
use chimera_core::storage::{SourceRef, TapeSource};
use chimera_core::ui::block_def::BlockDef;
use chimera_core::ui::block_registry::{
    ALL_CHAINS, PITCH, TAPE_CHAIN, TAPE_DECK, TAPE_MODEL, TAPE_SRC,
};
use chimera_core::ui::dungeon_map::page_label;
use chimera_core::ui::fmt::FmtBuf;
use chimera_core::ui::mod_grid::{block_name, block_tag};
use chimera_core::ui::view::{self, Models, SlotCtx, SourceState};
use chimera_core::ui::{draw, nav, theme};
use chimera_hal::{BLOCK_SIZE, EncoderId};
use common::tape::{held_plain, held_transwave, saw_with_burst, sine};
use screen::*;

mod cells;
mod deck;
mod edits;
mod models;
mod readouts;

type P = TapeEngineParams;
const SR: u32 = 48_000;

fn ctx_on(m: Way) -> SlotCtx {
    SlotCtx::read(&sound_on(m).params, chimera_core::addr::Op::A)
}

fn sound_on(m: Way) -> Sound {
    let mut s = Sound::init(EngineType::Tape);
    s.params.tape.set_way(m);
    s
}

/// `sound_on(m)` with TAPE running and no route into VCA: every cell its
/// machine reads can be heard (WOW dims at TAPE 0, LOOP's and PING's FADE
/// under an AMP route: tape_musical_ui_test).
fn live_on(m: Way) -> Sound {
    let mut s = sound_on(m);
    s.params.tape.tape = 0.3;
    s.mod_state = Default::default();
    s
}

fn labels(def: &BlockDef, ctx: &SlotCtx) -> Vec<&'static str> {
    (0..6).map(|i| view::view(def, i, ctx).label()).collect()
}

fn tape(id: ParamId) -> ParamAddr {
    ParamAddr::new(BlockRef::TapeEngine, id)
}

/// A UI on Part 1's TAPE init, at DECK.
fn ui_at_deck() -> chimera_core::ui::UiState {
    let mut ui = chimera_core::ui::UiState::new();
    load_init(&mut ui, EngineType::Tape);
    plus(&mut ui, 1); // SRC · DECK
    assert_eq!(page_def_id(&ui), TAPE_DECK.id);
    ui
}

fn upper(s: &str) -> String {
    s.to_ascii_uppercase()
}
