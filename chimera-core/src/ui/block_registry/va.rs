// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::EMPTY;
use super::voice::{
    AMP, AMP_SUB_PAGES, FILTER, FILTER_SUB_PAGES, MOD_MATRIX, MOD_SUB_PAGES, PART_MOD_SOURCES,
    PITCH,
};
use crate::addr::BlockRef;
use crate::dsp::va::VaParams;
use crate::ui::block_def::{BlockDef, ChainBlock, ChainDef2, ParamSlot, VizType};
use crate::ui::page::PageLayout;

// ---------------------------------------------------------------------------
// VA engine pages (spec § Pages): VA, then OSC 1, OSC 2 and NOISE beneath it
// ---------------------------------------------------------------------------

/// VA, the home. Ids 87-89: free, under the focus table's top. AMOUNT
/// reads BLEND, STAB STABILITY on the page (ADR 0129); their idents stay.
pub static VA_HOME: BlockDef = BlockDef {
    id: 87,
    name: "VA",
    short: "VA",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Va, VaParams::WAVE1),
        ParamSlot::param(BlockRef::Va, VaParams::WAVE2),
        ParamSlot::param(BlockRef::Va, VaParams::MODE),
        ParamSlot::param(BlockRef::Va, VaParams::AMOUNT).with_label(&"BLEND"),
        ParamSlot::param(BlockRef::Va, VaParams::SUB),
        ParamSlot::param(BlockRef::Va, VaParams::STAB).with_label(&"STABILITY"),
    ],
};

pub static VA_OSC1: BlockDef = BlockDef {
    id: 88,
    name: "Osc 1",
    short: "OSC1",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Va, VaParams::CRSE1).with_label(&"CRSE"),
        ParamSlot::param(BlockRef::Va, VaParams::FINE1).with_label(&"FINE"),
        ParamSlot::param(BlockRef::Va, VaParams::SHAPE1).with_label(&"SHAPE"),
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

pub static VA_OSC2: BlockDef = BlockDef {
    id: 89,
    name: "Osc 2",
    short: "OSC2",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Va, VaParams::CRSE2).with_label(&"CRSE"),
        ParamSlot::param(BlockRef::Va, VaParams::FINE2).with_label(&"FINE"),
        ParamSlot::param(BlockRef::Va, VaParams::SHAPE2).with_label(&"SHAPE"),
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// NOISE (ADR 0197): the voice's noise source, mixed beside SUB after
/// MODE. Id 110: the next past SETTINGS' 109.
pub static VA_NOISE: BlockDef = BlockDef {
    id: 110,
    name: "Noise",
    short: "NOISE",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Va, VaParams::NOISE_KIND),
        ParamSlot::param(BlockRef::Va, VaParams::NOISE).with_label(&"LEVEL"),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

static VA_SUB_PAGES: [&BlockDef; 4] = [&VA_OSC1, &VA_OSC2, &VA_NOISE, &PITCH];

/// VA · FLT · AMP · MOD: the voice chain behind VA's node.
static VA_BLOCKS: [ChainBlock; 4] = [
    ChainBlock::with_subs(&VA_HOME, &VA_SUB_PAGES),
    ChainBlock::with_subs(&FILTER, &FILTER_SUB_PAGES),
    ChainBlock::with_subs(&AMP, &AMP_SUB_PAGES),
    ChainBlock {
        def: &MOD_MATRIX,
        sub_pages: &MOD_SUB_PAGES,
        map: Some("MOD"),
    },
];

pub static VA_CHAIN: ChainDef2 =
    ChainDef2::new("VA", &VA_BLOCKS, &PART_MOD_SOURCES).with_home_def(&VA_HOME);
