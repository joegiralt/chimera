// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::EMPTY;
use super::voice::{
    AMP, AMP_SUB_PAGES, FILTER, FILTER_SUB_PAGES, MOD_MATRIX, MOD_SUB_PAGES, PART_MOD_SOURCES,
    PITCH,
};
use crate::addr::BlockRef;
use crate::dsp::modal::{ModalPage, ModalParams};
use crate::ui::block_def::{BlockDef, ChainBlock, ChainDef2, ParamSlot, VizType};
use crate::ui::page::PageLayout;

// ---------------------------------------------------------------------------
// Modal engine pages
// ---------------------------------------------------------------------------

/// EXC: the model's exciter; its cells follow MODEL.
pub static MODAL_EXC: BlockDef = BlockDef {
    id: 67,
    name: "Exciter",
    short: "EXC",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::modal_panel(ModalPage::Exciter, 0),
        ParamSlot::modal_panel(ModalPage::Exciter, 1),
        ParamSlot::modal_panel(ModalPage::Exciter, 2),
        ParamSlot::modal_panel(ModalPage::Exciter, 3),
        ParamSlot::modal_panel(ModalPage::Exciter, 4),
        ParamSlot::modal_panel(ModalPage::Exciter, 5),
    ],
};

/// Home: MODEL and the four macros.
pub static MODAL_1: BlockDef = BlockDef {
    id: 2,
    name: "Modal",
    short: "RES",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Modal, ModalParams::MODE),
        ParamSlot::param(BlockRef::Modal, ModalParams::STRUCTURE),
        ParamSlot::param(BlockRef::Modal, ModalParams::BRIGHT),
        ParamSlot::param(BlockRef::Modal, ModalParams::DAMP),
        ParamSlot::param(BlockRef::Modal, ModalParams::POS),
        EMPTY,
    ],
};

/// The model page: its cells follow MODEL.
pub static MODAL_2: BlockDef = BlockDef {
    id: 3,
    name: "Modal-2",
    short: "MDL2",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::modal_panel(ModalPage::Model, 0),
        ParamSlot::modal_panel(ModalPage::Model, 1),
        ParamSlot::modal_panel(ModalPage::Model, 2),
        ParamSlot::modal_panel(ModalPage::Model, 3),
        ParamSlot::modal_panel(ModalPage::Model, 4),
        ParamSlot::modal_panel(ModalPage::Model, 5),
    ],
};

static MODAL_SUB_PAGES: [&BlockDef; 2] = [&MODAL_2, &PITCH];

static MODAL_PLUCK_BLOCKS: [ChainBlock; 5] = [
    ChainBlock::page(&MODAL_EXC),
    ChainBlock::with_subs(&MODAL_1, &MODAL_SUB_PAGES),
    ChainBlock::with_subs(&FILTER, &FILTER_SUB_PAGES),
    ChainBlock::with_subs(&AMP, &AMP_SUB_PAGES),
    ChainBlock {
        def: &MOD_MATRIX,
        sub_pages: &MOD_SUB_PAGES,
        map: Some("MOD"),
    },
];

/// Modal's home is RES (ADR 0066).
pub static MODAL_PLUCK_CHAIN: ChainDef2 =
    ChainDef2::new("Modal Pluck", &MODAL_PLUCK_BLOCKS, &PART_MOD_SOURCES).with_home_def(&MODAL_1);
