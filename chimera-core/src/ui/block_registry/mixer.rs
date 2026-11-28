// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::EMPTY;
#[cfg(feature = "master-tape")]
use super::fx::TAPE;
use super::fx::{CHORUS, DELAY, DELAY_SUB_PAGES, EFX, EFX_SUB_PAGES, MASTER, MASTER_SUB_PAGES};
use crate::addr::BlockRef;
use crate::params::OutParams;
use crate::part::PartParams;
use crate::ui::block_def::{
    BlockDef, ChainBlock, ChainDef2, FxFlow, ParamSlot, SmartScope, VizType,
};
use crate::ui::page::PageLayout;

// ---------------------------------------------------------------------------
// Mixer channel strip
// ---------------------------------------------------------------------------

/// A Part's MIDI channel, mode, output, level, pan and pitch-bend range (spec § UI).
pub static PART: BlockDef = BlockDef {
    id: 27,
    name: "Part",
    short: "PRT",
    layout: PageLayout::CellGrid,
    viz: VizType::MixerLevels,
    params: [
        ParamSlot::param(BlockRef::Part, PartParams::CHANNEL),
        ParamSlot::param(BlockRef::Part, PartParams::MODE),
        ParamSlot::param(BlockRef::Part, PartParams::OUTPUT),
        ParamSlot::param(BlockRef::Part, PartParams::LEVEL),
        ParamSlot::param(BlockRef::Part, PartParams::PAN),
        ParamSlot::param(BlockRef::Part, PartParams::BEND),
    ],
};

/// PRT's sub-page: a Part's share of the voice pool beside MONO/POLY
/// (ADR 0281). MODE is PRT's too.
pub static PART_VOICES: BlockDef = BlockDef {
    id: 117,
    name: "Voices",
    short: "VOI",
    layout: PageLayout::CellGrid,
    viz: VizType::MixerLevels,
    params: [
        ParamSlot::param(BlockRef::Part, PartParams::MODE),
        ParamSlot::param(BlockRef::Part, PartParams::MAX_VOICES),
        ParamSlot::param(BlockRef::Part, PartParams::RESERVE),
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// PRT's second sub-page: the Part's channel EQ (ADR 0284), TILT and LO
/// CUT, before LEVEL, PAN and the sends, and its SMART EQ ROLE; the band
/// shows SMART EQ's four live cuts on the Part (ADR 0296).
pub static PART_EQ: BlockDef = BlockDef {
    id: 118,
    name: "EQ",
    short: "EQ",
    layout: PageLayout::CellGrid,
    viz: VizType::SmartEq(SmartScope::Part),
    params: [
        ParamSlot::param(BlockRef::Part, PartParams::TILT),
        ParamSlot::param(BlockRef::Part, PartParams::LO_CUT),
        ParamSlot::param(BlockRef::Part, PartParams::ROLE),
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

pub static SENDS: BlockDef = BlockDef {
    id: 30,
    name: "Sends",
    short: "SND",
    layout: PageLayout::CellGrid,
    viz: VizType::EffectsFlow(FxFlow::Sends),
    params: [
        ParamSlot::param(BlockRef::Out, OutParams::SEND1),
        ParamSlot::param(BlockRef::Out, OutParams::SEND2),
        ParamSlot::param(BlockRef::Out, OutParams::SEND3),
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// MIX + B<n>: Part n's mix settings, then the shared FX (spec § UI).
/// TAPE sits before MASTER only with `master-tape` (ADR 0055).
static MIXER_CHANNEL_BLOCKS: &[ChainBlock] = &[
    ChainBlock::with_subs(&PART, &[&PART_VOICES, &PART_EQ]),
    ChainBlock::page(&SENDS),
    ChainBlock::page(&CHORUS),
    ChainBlock::with_subs(&DELAY, &DELAY_SUB_PAGES),
    ChainBlock::with_subs(&EFX, &EFX_SUB_PAGES),
    // Seven nodes sit 32 px apart: REEL beside a pill doesn't fit, so the
    // map says MTP, ADR 0170's short for the master tape (private #646).
    #[cfg(feature = "master-tape")]
    ChainBlock {
        def: &TAPE,
        sub_pages: &[],
        map: Some("MTP"),
    },
    ChainBlock::with_subs(&MASTER, &MASTER_SUB_PAGES),
];

/// Where the mixer opens: SENDS, not PART, whose C is OUT (ADR 0057).
pub const MIXER_HOME: usize = 1;
/// PART's node: remembered only from mixer to mixer (ADR 0057).
pub const MIXER_PART: usize = 0;

/// The mixer's home is SENDS (ADR 0057).
pub static MIXER_CHANNEL_CHAIN: ChainDef2 =
    ChainDef2::new("Mixer", MIXER_CHANNEL_BLOCKS, &[]).with_home_def(&SENDS);
const _: () = assert!(MIXER_CHANNEL_BLOCKS[MIXER_HOME].def.id == SENDS.id);
const _: () = assert!(MIXER_CHANNEL_BLOCKS[MIXER_PART].def.id == PART.id);
