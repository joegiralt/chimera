// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM's chain: FLT · AMP · MOD for now; its TONES pages come with the
//! next step (PRISM plan Task 7).

use super::voice::{
    AMP, AMP_SUB_PAGES, FILTER, FILTER_SUB_PAGES, MOD_MATRIX, MOD_SUB_PAGES, PART_MOD_SOURCES,
};
use crate::ui::block_def::{ChainBlock, ChainDef2};

static PRISM_BLOCKS: [ChainBlock; 3] = [
    ChainBlock::with_subs(&FILTER, &FILTER_SUB_PAGES),
    ChainBlock::with_subs(&AMP, &AMP_SUB_PAGES),
    ChainBlock {
        def: &MOD_MATRIX,
        sub_pages: &MOD_SUB_PAGES,
        map: Some("MOD"),
    },
];

pub static PRISM_CHAIN: ChainDef2 =
    ChainDef2::new("PRISM", &PRISM_BLOCKS, &PART_MOD_SOURCES).with_home_def(&FILTER);
