// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::voice::{
    AMP, AMP_SUB_PAGES, FILTER, FILTER_SUB_PAGES, MOD_MATRIX, MOD_SUB_PAGES, PART_MOD_SOURCES,
    PITCH,
};
use crate::addr::{BlockRef, Op};
use crate::block::ParamId;
use crate::dsp::algo::params::{AlgoOpParams, AlgoParams};
use crate::params::OutParams;
use crate::ui::block_def::{BlockDef, ChainBlock, ChainDef2, ParamSlot, VizType};
use crate::ui::op_page::ALGO_OP_PAGES;
use crate::ui::page::PageLayout;

// ---------------------------------------------------------------------------
// Algo engine: group pages, one parameter across operators 1–6 (spec § UI)
// ---------------------------------------------------------------------------

const fn op_row(id: ParamId) -> [ParamSlot; 6] {
    [
        ParamSlot::param(BlockRef::AlgoOp(Op::A), id).with_label(&"OP1"),
        ParamSlot::param(BlockRef::AlgoOp(Op::B), id).with_label(&"OP2"),
        ParamSlot::param(BlockRef::AlgoOp(Op::C), id).with_label(&"OP3"),
        ParamSlot::param(BlockRef::AlgoOp(Op::D), id).with_label(&"OP4"),
        ParamSlot::param(BlockRef::AlgoOp(Op::E), id).with_label(&"OP5"),
        ParamSlot::param(BlockRef::AlgoOp(Op::F), id).with_label(&"OP6"),
    ]
}

const fn group(id: u16, name: &'static str, short: &'static str, param: ParamId) -> BlockDef {
    BlockDef {
        id,
        name,
        short,
        layout: PageLayout::CellGrid,
        viz: VizType::None,
        params: op_row(param),
    }
}

/// An envelope stage's group: the band draws the focused operator's envelope.
const fn env_group(id: u16, name: &'static str, short: &'static str, param: ParamId) -> BlockDef {
    BlockDef {
        viz: VizType::OpEnv,
        ..group(id, name, short, param)
    }
}

/// The OSC node's home page; its short name labels the node on the map.
pub static ALGO_WAVE: BlockDef = group(42, "Wave", "OSC", AlgoOpParams::WAVE);
pub static ALGO_LEVEL: BlockDef = group(44, "Level", "LVL", AlgoOpParams::LEVEL);
pub static ALGO_COARSE: BlockDef = group(45, "Coarse", "CRS", AlgoOpParams::COARSE);
pub static ALGO_FINE: BlockDef = group(46, "Fine", "FIN", AlgoOpParams::FINE);
pub static ALGO_DETUNE: BlockDef = group(47, "Detune", "DET", AlgoOpParams::DETUNE);
pub static ALGO_VELOCITY: BlockDef = group(48, "Velocity", "VEL", AlgoOpParams::VELOCITY);
pub static ALGO_AR: BlockDef = env_group(49, "Attack Rate", "AR", AlgoOpParams::AR);
pub static ALGO_D1R: BlockDef = env_group(50, "Decay 1 Rate", "D1R", AlgoOpParams::D1R);
pub static ALGO_D1L: BlockDef = env_group(51, "Decay 1 Lvl", "D1L", AlgoOpParams::D1L);
pub static ALGO_D2R: BlockDef = env_group(52, "Decay 2 Rate", "D2R", AlgoOpParams::D2R);
pub static ALGO_RR: BlockDef = env_group(53, "Release Rate", "RR", AlgoOpParams::RR);
pub static ALGO_RATE_SCALE: BlockDef = group(54, "Rate Scale", "RS", AlgoOpParams::RATE_SCALE);
/// What FBK's group page shows in its band: the live scope (ADR 0298,
/// 2026-11-20), where feedback is seen bending the wave.
/// `VizType::AlgoDiagram` would show the chart and its loops here instead:
/// the one line to flip.
pub const FBK_BAND: VizType = VizType::None;

pub static ALGO_FEEDBACK: BlockDef = BlockDef {
    viz: FBK_BAND,
    ..group(55, "Feedback", "FBK", AlgoOpParams::FEEDBACK)
};

/// One FRMT per operator, on OSC while any operator is a formant.
pub static ALGO_FORMANT: BlockDef = group(106, "Formant", "FRM", AlgoOpParams::FRMT);

pub static ALGO_ALG: BlockDef = BlockDef {
    id: 43,
    name: "Algorithm",
    short: "ALG",
    layout: PageLayout::CellGrid,
    viz: VizType::AlgoDiagram,
    params: [
        ParamSlot::param(BlockRef::Algo, AlgoParams::ALG_A),
        ParamSlot::param(BlockRef::Algo, AlgoParams::ALG_B),
        ParamSlot::param(BlockRef::Algo, AlgoParams::MORPH),
        ParamSlot::param(BlockRef::Algo, AlgoParams::TRANSPOSE),
        ParamSlot::param(BlockRef::Out, OutParams::VOLUME).with_label(&"VOL"),
        ParamSlot::param(BlockRef::Algo, AlgoParams::VOWEL),
    ],
};

/// WAVE is the OSC node's home; FINE's DETUNE and the five ENV stages sit
/// right after their group (sub-pages are one level deep), then OP1–OP6.
pub(crate) static ALGO_OSC_SUB_PAGES: [&BlockDef; 18] = [
    &ALGO_COARSE,
    &ALGO_FINE,
    &ALGO_DETUNE,
    &ALGO_LEVEL,
    &ALGO_VELOCITY,
    &ALGO_AR,
    &ALGO_D1R,
    &ALGO_D1L,
    &ALGO_D2R,
    &ALGO_RR,
    &ALGO_RATE_SCALE,
    &ALGO_FEEDBACK,
    &ALGO_OP_PAGES[0],
    &ALGO_OP_PAGES[1],
    &ALGO_OP_PAGES[2],
    &ALGO_OP_PAGES[3],
    &ALGO_OP_PAGES[4],
    &ALGO_OP_PAGES[5],
];

/// `ALGO_OSC_SUB_PAGES` with the FORMANT page first.
static ALGO_FORMANT_OSC_SUB_PAGES: [&BlockDef; 19] = {
    let mut a = [&ALGO_FORMANT; 19];
    let mut i = 0;
    while i < 18 {
        a[i + 1] = ALGO_OSC_SUB_PAGES[i];
        i += 1;
    }
    a
};

/// ALGO is the engine's home: first on the map, where entering the chain lands.
pub(crate) static ALGO_BLOCKS: [ChainBlock; 5] = [
    ChainBlock::with_subs(&ALGO_ALG, &[&PITCH]),
    ChainBlock::with_subs(&ALGO_WAVE, &ALGO_OSC_SUB_PAGES),
    ChainBlock::with_subs(&FILTER, &FILTER_SUB_PAGES),
    ChainBlock::with_subs(&AMP, &AMP_SUB_PAGES),
    ChainBlock {
        def: &MOD_MATRIX,
        sub_pages: &MOD_SUB_PAGES,
        map: Some("MOD"),
    },
];

pub static ALGO_CHAIN: ChainDef2 = ChainDef2::new("Algo", &ALGO_BLOCKS, &PART_MOD_SOURCES);

static ALGO_FORMANT_BLOCKS: [ChainBlock; 5] = {
    let mut b = [ALGO_BLOCKS[0]; 5];
    let mut i = 1;
    while i < 5 {
        b[i] = ALGO_BLOCKS[i];
        i += 1;
    }
    b[1] = ChainBlock::with_subs(&ALGO_WAVE, &ALGO_FORMANT_OSC_SUB_PAGES);
    b
};

/// ALGO's chain while an operator is a formant or a noise band.
pub static ALGO_FORMANT_CHAIN: ChainDef2 =
    ChainDef2::new("Algo", &ALGO_FORMANT_BLOCKS, &PART_MOD_SOURCES);
