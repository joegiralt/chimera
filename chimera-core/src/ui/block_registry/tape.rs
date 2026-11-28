// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::EMPTY;
use super::voice::{
    AMP, AMP_SUB_PAGES, FILTER, FILTER_SUB_PAGES, MOD_MATRIX, MOD_SUB_PAGES, PART_MOD_SOURCES,
    PITCH,
};
use crate::addr::BlockRef;
use crate::dsp::tape_engine::TapeEngineParams;
use crate::params::OutParams;
use crate::ui::block_def::{BlockDef, ChainBlock, ChainDef2, MachineSlot, ParamSlot, VizType};
use crate::ui::page::PageLayout;

// ---------------------------------------------------------------------------
// TAPE engine pages (spec § 3): SRC · DECK, the model page under DECK
// ---------------------------------------------------------------------------

/// SRC: the source and the window it plays. Ids 93–95: POOL took 92.
pub static TAPE_SRC: BlockDef = BlockDef {
    id: 93,
    name: "Source",
    short: "SRC",
    layout: PageLayout::CellGrid,
    viz: VizType::Strip,
    params: [
        ParamSlot::source(),
        ParamSlot::param(BlockRef::TapeEngine, TapeEngineParams::START),
        ParamSlot::param(BlockRef::TapeEngine, TapeEngineParams::END),
        ParamSlot::param(BlockRef::Out, OutParams::VOLUME).with_label(&"VOL"),
        EMPTY,
        EMPTY,
    ],
};

/// DECK, the home: MODEL, then every knob that moves the machine's glyph
/// as the machine labels them (ADR 0178).
pub static TAPE_DECK: BlockDef = BlockDef {
    id: 94,
    name: "Deck",
    short: "DECK",
    layout: PageLayout::CellGrid,
    viz: VizType::Strip,
    params: [
        ParamSlot::param(BlockRef::TapeEngine, TapeEngineParams::MODEL),
        ParamSlot::machine(MachineSlot::Deck(0)),
        ParamSlot::machine(MachineSlot::Deck(1)),
        ParamSlot::machine(MachineSlot::Deck(2)),
        ParamSlot::machine(MachineSlot::Deck(3)),
        ParamSlot::machine(MachineSlot::Deck(4)),
    ],
};

/// The model page: named by the machine, TAPE, AGE and WOW in the same
/// cells on every machine, then the machine's other cells (ADR 0178).
pub static TAPE_MODEL: BlockDef = BlockDef {
    id: 95,
    name: "Machine",
    short: "MCH",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::TapeEngine, TapeEngineParams::TAPE),
        ParamSlot::param(BlockRef::TapeEngine, TapeEngineParams::AGE),
        ParamSlot::param(BlockRef::TapeEngine, TapeEngineParams::WOW),
        ParamSlot::machine(MachineSlot::Page(0)),
        ParamSlot::machine(MachineSlot::Page(1)),
        ParamSlot::machine(MachineSlot::Page(2)),
    ],
};

static TAPE_SUB_PAGES: [&BlockDef; 2] = [&TAPE_MODEL, &PITCH];

/// SRC · DECK · FLT · AMP · MOD: ALGO's shape with MODAL's first
/// node; the model page and PIT under DECK.
static TAPE_BLOCKS: [ChainBlock; 5] = [
    ChainBlock::page(&TAPE_SRC),
    ChainBlock::with_subs(&TAPE_DECK, &TAPE_SUB_PAGES),
    ChainBlock::with_subs(&FILTER, &FILTER_SUB_PAGES),
    ChainBlock::with_subs(&AMP, &AMP_SUB_PAGES),
    ChainBlock {
        def: &MOD_MATRIX,
        sub_pages: &MOD_SUB_PAGES,
        map: Some("MOD"),
    },
];

/// TAPE's home is DECK (ADR 0066, MODAL's rule).
pub static TAPE_CHAIN: ChainDef2 =
    ChainDef2::new("Tape", &TAPE_BLOCKS, &PART_MOD_SOURCES).with_home_def(&TAPE_DECK);
