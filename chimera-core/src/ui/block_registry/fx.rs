// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::EMPTY;
use crate::addr::BlockRef;
use crate::dsp::chorus::ChorusParams;
use crate::dsp::comp::CompParams;
use crate::dsp::delay::DelayParams;
use crate::dsp::reverb::ReverbParams;
#[cfg(feature = "master-tape")]
use crate::dsp::tape::TapeParams;
use crate::ui::block_def::{BlockDef, FxFlow, FxNode, ParamSlot, SmartScope, VizType};
use crate::ui::page::PageLayout;
use crate::ui::reverb_panel::RevPage;

// ---------------------------------------------------------------------------
// FX / Mix chain
// ---------------------------------------------------------------------------

pub static EFX: BlockDef = BlockDef {
    id: 16,
    name: "Reverb",
    short: "REV",
    layout: PageLayout::CellGrid,
    viz: VizType::EffectsFlow(FxFlow::Effect(FxNode::Reverb)),
    // TYPE · the TYPE's four knobs · MIX (reverb TYPEs spec § Pages):
    // the level always in the same place.
    params: [
        ParamSlot::param(BlockRef::Reverb, ReverbParams::TYPE),
        ParamSlot::reverb_panel(RevPage::Main, 0),
        ParamSlot::reverb_panel(RevPage::Main, 1),
        ParamSlot::reverb_panel(RevPage::Main, 2),
        ParamSlot::reverb_panel(RevPage::Main, 3),
        ParamSlot::param(BlockRef::Reverb, ReverbParams::MIX),
    ],
};

/// REV › MORE: PRE-DLY · DAMP, SHAPE or CURVE · SMEAR · RATE · SYNC, by
/// the TYPE's panel; QUAD shows RATE only.
pub static EFX_MORE: BlockDef = BlockDef {
    id: 96,
    name: "Reverb More",
    short: "MORE",
    layout: PageLayout::CellGrid,
    viz: VizType::EffectsFlow(FxFlow::Effect(FxNode::Reverb)),
    params: [
        ParamSlot::reverb_panel(RevPage::More, 0),
        ParamSlot::reverb_panel(RevPage::More, 1),
        ParamSlot::reverb_panel(RevPage::More, 2),
        ParamSlot::reverb_panel(RevPage::More, 3),
        ParamSlot::reverb_panel(RevPage::More, 4),
        ParamSlot::reverb_panel(RevPage::More, 5),
    ],
};

/// REV › MORE 2: HALL's DENSITY (ADR 0095 § HALL, as built); empty
/// under the other TYPEs.
pub static EFX_MORE2: BlockDef = BlockDef {
    id: 97,
    name: "Reverb More 2",
    short: "MOR2",
    layout: PageLayout::CellGrid,
    viz: VizType::EffectsFlow(FxFlow::Effect(FxNode::Reverb)),
    params: [
        ParamSlot::reverb_panel(RevPage::More2, 0),
        ParamSlot::reverb_panel(RevPage::More2, 1),
        ParamSlot::reverb_panel(RevPage::More2, 2),
        ParamSlot::reverb_panel(RevPage::More2, 3),
        ParamSlot::reverb_panel(RevPage::More2, 4),
        ParamSlot::reverb_panel(RevPage::More2, 5),
    ],
};

/// REV › DUCK (ADR 0295): AMOUNT · RELEASE, the return turned down
/// under its own input, under every TYPE. Id 119: the next past PRT ›
/// EQ's 118.
pub static EFX_DUCK: BlockDef = BlockDef {
    id: 119,
    name: "Reverb Duck",
    short: "DUCK",
    layout: PageLayout::CellGrid,
    viz: VizType::EffectsFlow(FxFlow::Effect(FxNode::Reverb)),
    params: [
        ParamSlot::param(BlockRef::Reverb, ReverbParams::DUCK).with_label(&"AMOUNT"),
        ParamSlot::param(BlockRef::Reverb, ReverbParams::DUCK_RELEASE),
        // The return's SMART EQ role (ADR 0296), MST › LVL's REV ROLE: what
        // else turns the return down, beside the duck.
        ParamSlot::param(BlockRef::Reverb, ReverbParams::ROLE).with_label(&"SMART ROLE"),
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// MORE, DUCK, then MORE 2 last: HALL's alone, skipped going down under
/// the other TYPEs (`nav::skip_empty_rev`).
pub(super) static EFX_SUB_PAGES: [&BlockDef; 3] = [&EFX_MORE, &EFX_DUCK, &EFX_MORE2];

pub static CHORUS: BlockDef = BlockDef {
    id: 18,
    name: "Chorus",
    short: "CHR",
    layout: PageLayout::CellGrid,
    viz: VizType::EffectsFlow(FxFlow::Effect(FxNode::Chorus)),
    params: [
        ParamSlot::param(BlockRef::Chorus, ChorusParams::MODE),
        ParamSlot::param(BlockRef::Chorus, ChorusParams::RATE),
        ParamSlot::param(BlockRef::Chorus, ChorusParams::DEPTH),
        ParamSlot::param(BlockRef::Chorus, ChorusParams::MIX),
        EMPTY,
        EMPTY,
    ],
};

pub static DELAY: BlockDef = BlockDef {
    id: 19,
    name: "Delay",
    short: "DLY",
    layout: PageLayout::CellGrid,
    viz: VizType::EffectsFlow(FxFlow::Effect(FxNode::Delay)),
    // TYPE · the shared five (ADR 0202): TAPE's own in DLY › CHAR,
    // GRAIN's in DLY › GRAIN.
    params: [
        ParamSlot::param(BlockRef::Delay, DelayParams::TYPE),
        ParamSlot::param(BlockRef::Delay, DelayParams::TIME_MS),
        ParamSlot::param(BlockRef::Delay, DelayParams::FEEDBACK),
        ParamSlot::param(BlockRef::Delay, DelayParams::TONE),
        ParamSlot::param(BlockRef::Delay, DelayParams::REV_SEND),
        ParamSlot::param(BlockRef::Delay, DelayParams::MIX),
    ],
};

/// The delay's SYNC cell: empty without ORBIT, whose clock is the only
/// tempo (private #367).
const SYNC_CELL: ParamSlot = if cfg!(feature = "orbit") {
    ParamSlot::param(BlockRef::Delay, DelayParams::SYNC)
} else {
    EMPTY
};

/// DLY › CHAR: TAPE's character, off the delay's main page (FX diet spec
/// § UI).
pub static DELAY_CHAR: BlockDef = BlockDef {
    id: 56,
    name: "Delay Char",
    short: "CHAR",
    layout: PageLayout::CellGrid,
    viz: VizType::EffectsFlow(FxFlow::Effect(FxNode::Delay)),
    params: [
        ParamSlot::param(BlockRef::Delay, DelayParams::WOW_FLUTTER),
        ParamSlot::param(BlockRef::Delay, DelayParams::SATURATION),
        EMPTY,
        EMPTY,
        // SYNC, both TYPEs', in cell E here and on DLY › GRAIN (ADR 0302).
        SYNC_CELL,
        EMPTY,
    ],
};

/// DLY › GRAIN: GRAIN's four (ADR 0202). A table, no code, so bank 1
/// stays frozen (ADR 0198): the page is there under TAPE too, its knobs
/// held for GRAIN.
pub static DELAY_GRAIN: BlockDef = BlockDef {
    id: 111,
    name: "Delay Grain",
    short: "GRAIN",
    layout: PageLayout::CellGrid,
    viz: VizType::EffectsFlow(FxFlow::Effect(FxNode::Delay)),
    params: [
        ParamSlot::param(BlockRef::Delay, DelayParams::SIZE),
        ParamSlot::param(BlockRef::Delay, DelayParams::DENSITY),
        ParamSlot::param(BlockRef::Delay, DelayParams::PITCH),
        ParamSlot::param(BlockRef::Delay, DelayParams::TEXTURE),
        SYNC_CELL,
        EMPTY,
    ],
};

pub(super) static DELAY_SUB_PAGES: [&BlockDef; 2] = [&DELAY_CHAR, &DELAY_GRAIN];

/// Tape on DAC pair 1 (FX diet spec § Tape); only with `master-tape`
/// (ADR 0055).
#[cfg(feature = "master-tape")]
pub static TAPE: BlockDef = BlockDef {
    id: 57,
    name: "Reel",
    short: "REEL",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Tape, TapeParams::DRIVE),
        ParamSlot::param(BlockRef::Tape, TapeParams::TONE),
        ParamSlot::param(BlockRef::Tape, TapeParams::WOW),
        ParamSlot::param(BlockRef::Tape, TapeParams::MIX),
        EMPTY,
        EMPTY,
    ],
};

pub static MASTER: BlockDef = BlockDef {
    id: 20,
    name: "Master",
    short: "MST",
    layout: PageLayout::BigViz,
    viz: VizType::CompressorCurve,
    params: [
        ParamSlot::param(BlockRef::Comp, CompParams::THRESH),
        ParamSlot::param(BlockRef::Comp, CompParams::RATIO),
        ParamSlot::param(BlockRef::Comp, CompParams::ATTACK),
        ParamSlot::param(BlockRef::Comp, CompParams::RELEASE),
        // KEY (ADR 0303), beside the curve and the meter it moves; MAKEUP
        // is a level, on MST › LVL.
        ParamSlot::param(BlockRef::Comp, CompParams::KEY),
        ParamSlot::param(BlockRef::Comp, CompParams::MIX),
    ],
};

/// MST › LEVEL: the legacy VOL and PAN, off the compressor's page (FX diet
/// spec § UI; an assumed default, pending sign-off); the
/// compressor's MAKEUP, a level, moved here for KEY (ADR 0303); and SMART EQ
/// and AMOUNT (ADR 0296), the master's own mix settings, and the reverb
/// return's role in it (cell F, `LevelCell::WashRole`); its band every
/// Part's live SMART EQ cuts and the return's. A page of their own would take a new page
/// id, and `FocusMemory` (a byte an id) grows past D2 on bench-algo.
pub static MASTER_LEVEL: BlockDef = BlockDef {
    id: 58,
    name: "Level",
    short: "LVL",
    layout: PageLayout::CellGrid,
    viz: VizType::SmartEq(SmartScope::All),
    params: [
        ParamSlot::param(BlockRef::Comp, CompParams::VOL),
        ParamSlot::param(BlockRef::Comp, CompParams::PAN),
        ParamSlot::param(BlockRef::Comp, CompParams::MAKEUP),
        ParamSlot::param(BlockRef::Comp, CompParams::SMART_EQ),
        ParamSlot::param(BlockRef::Comp, CompParams::AMOUNT),
        ParamSlot::param(BlockRef::Reverb, ReverbParams::ROLE),
    ],
};

pub(super) static MASTER_SUB_PAGES: [&BlockDef; 1] = [&MASTER_LEVEL];
