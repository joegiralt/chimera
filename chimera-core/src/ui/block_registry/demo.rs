// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::EMPTY;
use crate::addr::{BlockRef, Op};
use crate::dsp::algo::params::{AlgoOpParams, AlgoParams};
use crate::dsp::chorus::ChorusParams;
use crate::dsp::delay::DelayParams;
use crate::dsp::modal::ModalParams;
use crate::dsp::reverb::ReverbParams;
use crate::dsp::voice_fx::params::VoiceFxParams;
use crate::params::{FilterParams, OutParams};
use crate::ui::block_def::{BlockDef, ChainBlock, ParamSlot, VizType};
use crate::ui::page::{PageLayout, ValFmt};
use crate::ui::theme_settings::ThemeSettings;

// ---------------------------------------------------------------------------
// DEMO pages (UI component storyboard)
// ---------------------------------------------------------------------------

pub static DEMO_WAVES: BlockDef = BlockDef {
    id: 36,
    name: "Waves",
    short: "WAV",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::legacy(&"CLIP", &ValFmt::Uni),
        ParamSlot::legacy(&"WAVE", &ValFmt::Uni),
        ParamSlot::legacy(&"PW", &ValFmt::Uni),
        ParamSlot::legacy(&"FOLD", &ValFmt::Uni),
        ParamSlot::legacy(&"TILT", &ValFmt::Bi),
        ParamSlot::legacy(&"SYM", &ValFmt::Bi),
    ],
};

pub static DEMO_SHAPES: BlockDef = BlockDef {
    id: 37,
    name: "Shapes",
    short: "SHP",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::legacy(&"ARC", &ValFmt::Uni),
        ParamSlot::legacy(&"LEVEL", &ValFmt::Uni),
        ParamSlot::legacy(&"PAN", &ValFmt::Bi),
        ParamSlot::legacy(&"D/W", &ValFmt::Bi),
        ParamSlot::legacy(&"CUBE", &ValFmt::Uni),
        ParamSlot::legacy(&"STACK", &ValFmt::Uni),
    ],
};

pub static DEMO_MOTION: BlockDef = BlockDef {
    id: 38,
    name: "Motion",
    short: "MOT",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::legacy(&"RIPPL", &ValFmt::Uni),
        ParamSlot::legacy(&"BURST", &ValFmt::Uni),
        ParamSlot::legacy(&"ORBIT", &ValFmt::Uni),
        ParamSlot::legacy(&"SCATR", &ValFmt::Uni),
        ParamSlot::legacy(&"BOUNC", &ValFmt::Bi),
        ParamSlot::legacy(&"PULSE", &ValFmt::Uni),
    ],
};

pub static DEMO_MATRIX: BlockDef = BlockDef {
    id: 39,
    name: "Matrix",
    short: "MTX",
    layout: PageLayout::Matrix,
    viz: VizType::None,
    params: [EMPTY; 6],
};

pub static DEMO_FM: BlockDef = BlockDef {
    id: 40,
    name: "FM Icons",
    short: "FM",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::legacy(&"ALGO", &ValFmt::Int(7)),
        ParamSlot::legacy(&"LOOP", &ValFmt::Uni),
        ParamSlot::legacy(&"SPIRL", &ValFmt::Uni),
        ParamSlot::legacy(&"WAVE", &ValFmt::Uni),
        EMPTY,
        EMPTY,
    ],
};

// One page per focus glyph: its slots bind the params that drive it.

/// GLYPH: ARC, on two real ARC params. a: unipolar (RESO), b: bipolar
/// from 12:00 (PAN).
pub static DEMO_GLYPH_ARC: BlockDef = BlockDef {
    id: 70,
    name: "Glyph: Arc",
    short: "ARC",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Filter, FilterParams::RESONANCE).with_label(&"UNI"),
        ParamSlot::param(BlockRef::Out, OutParams::PAN).with_label(&"BI"),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// Glyph pages take ids 70 and up (68–69 are nav-core's CHANNELS and
/// OUTPUTS); raise `focus::MAX_PAGES` when one needs it.
/// GLYPH: NONE. a steps MODEL's words, which get the whole band.
pub static DEMO_GLYPH_NONE: BlockDef = BlockDef {
    id: 71,
    name: "Glyph: None",
    short: "NONE",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Modal, ModalParams::MODE),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// GLYPH: SWITCH. a flips THEME's HINTS, OFF / ON (LFO SYNC, once its
/// param, draws the LFO's own glyph: ADR 0177).
pub static DEMO_GLYPH_SWITCH: BlockDef = BlockDef {
    id: 72,
    name: "Glyph: Switch",
    short: "SW",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Theme, ThemeSettings::HINTS),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// GLYPH: LEVEL. a: a continuous level (VOLUME, 8 ticks); b: a stepped
/// one (operator A's FDBK, 0..7, a tick per step).
pub static DEMO_GLYPH_LEVEL: BlockDef = BlockDef {
    id: 73,
    name: "Glyph: Level",
    short: "LVL",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Out, OutParams::VOLUME),
        ParamSlot::param(BlockRef::AlgoOp(Op::A), AlgoOpParams::FEEDBACK),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// GLYPH: CROSSFADER. a: ALG A to ALG B (MORPH); b: dry to wet (the FX
/// slot's MIX). The cap follows the set value, never modulation.
pub static DEMO_GLYPH_XF: BlockDef = BlockDef {
    id: 74,
    name: "Glyph: Crossfader",
    short: "XF",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Algo, AlgoParams::MORPH),
        ParamSlot::param(BlockRef::VoiceFx, VoiceFxParams::MIX),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// GLYPH: BRAID, the chorus braid (the chorus specs carry it): a MODE,
/// b RATE, c DEPTH, d MIX, each emphasised when focused.
pub static DEMO_GLYPH_BRAID: BlockDef = BlockDef {
    id: 75,
    name: "Glyph: Braid",
    short: "BRD",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Chorus, ChorusParams::MODE),
        ParamSlot::param(BlockRef::Chorus, ChorusParams::RATE),
        ParamSlot::param(BlockRef::Chorus, ChorusParams::DEPTH),
        ParamSlot::param(BlockRef::Chorus, ChorusParams::MIX),
        EMPTY,
        EMPTY,
    ],
};

/// GLYPH: RINGS, the delay rings (the delay specs carry them): a TIME,
/// b FDBK, c TONE, d MIX, e MECHANICS, f SAT (REV, read too, has no slot
/// here).
pub static DEMO_GLYPH_RINGS: BlockDef = BlockDef {
    id: 76,
    name: "Glyph: Rings",
    short: "RNG",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Delay, DelayParams::TIME_MS),
        ParamSlot::param(BlockRef::Delay, DelayParams::FEEDBACK),
        ParamSlot::param(BlockRef::Delay, DelayParams::TONE),
        ParamSlot::param(BlockRef::Delay, DelayParams::MIX),
        ParamSlot::param(BlockRef::Delay, DelayParams::WOW_FLUTTER),
        ParamSlot::param(BlockRef::Delay, DelayParams::SATURATION),
    ],
};

/// GLYPH: CUBE, the reverb cube (the reverb specs carry it): a SIZE,
/// b TIME, c DAMP, d MIX, e SMEAR, f RATE, each emphasised when focused.
pub static DEMO_GLYPH_CUBE: BlockDef = BlockDef {
    id: 77,
    name: "Glyph: Cube",
    short: "CUB",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Reverb, ReverbParams::SIZE),
        ParamSlot::param(BlockRef::Reverb, ReverbParams::TIME),
        ParamSlot::param(BlockRef::Reverb, ReverbParams::DAMPING),
        ParamSlot::param(BlockRef::Reverb, ReverbParams::MIX),
        ParamSlot::param(BlockRef::Reverb, ReverbParams::SMEAR),
        ParamSlot::param(BlockRef::Reverb, ReverbParams::RATE),
    ],
};

/// GLYPH: STAFF. a: TRANSPOSE, a note on the staff by semitones.
pub static DEMO_GLYPH_STAFF: BlockDef = BlockDef {
    id: 90,
    name: "Glyph: Staff",
    short: "STF",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Algo, AlgoParams::TRANSPOSE),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// GLYPH: WAVE (SCP: WAV is the WAVES demo). a: operator A's WAVE, a scope
/// tracing its table.
pub static DEMO_GLYPH_WAVE: BlockDef = BlockDef {
    id: 91,
    name: "Glyph: Wave",
    short: "SCP",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::AlgoOp(Op::A), AlgoOpParams::WAVE),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// The DEMO pages, one SETTINGS leaf each (`leaves::DEMO_LEAVES`).
pub static DEMO_BLOCKS: [ChainBlock; 15] = [
    ChainBlock::page(&DEMO_WAVES),
    ChainBlock::page(&DEMO_SHAPES),
    ChainBlock::page(&DEMO_MOTION),
    ChainBlock::page(&DEMO_FM),
    ChainBlock::page(&DEMO_MATRIX),
    ChainBlock::page(&DEMO_GLYPH_ARC),
    ChainBlock::page(&DEMO_GLYPH_NONE),
    ChainBlock::page(&DEMO_GLYPH_SWITCH),
    ChainBlock::page(&DEMO_GLYPH_LEVEL),
    ChainBlock::page(&DEMO_GLYPH_XF),
    ChainBlock::page(&DEMO_GLYPH_STAFF),
    ChainBlock::page(&DEMO_GLYPH_WAVE),
    ChainBlock::page(&DEMO_GLYPH_BRAID),
    ChainBlock::page(&DEMO_GLYPH_RINGS),
    ChainBlock::page(&DEMO_GLYPH_CUBE),
];
