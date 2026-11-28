// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::EMPTY;
use super::mixer::SENDS;
use crate::addr::BlockRef;
use crate::dsp::modulator::{EnvSlot, LfoSlot};
use crate::dsp::voice_fx::params::VoiceFxParams;
use crate::modulation::{MAX_MOD_SOURCES, ModSource};
use crate::params::{EnvParams, FilterParams, OutParams, PitchParams};
use crate::ui::block_def::{BlockDef, ParamSlot, VizType};
use crate::ui::page::PageLayout;

// ---------------------------------------------------------------------------
// Voice pitch (ADR 0042): a sub-page of every engine's node
// ---------------------------------------------------------------------------

/// PIT: the voice's PITCH and FINE, a steal's STEAL and GLIDE TIME
/// (private #254), and PITCH's SNAP (TAPE Task 12b); F is free. The scope reads
/// the sounding pitch in its corner (ADR 0201).
pub static PITCH: BlockDef = BlockDef {
    id: 66,
    name: "Pitch",
    short: "PIT",
    layout: PageLayout::CellGrid,
    viz: VizType::Tuner,
    params: [
        ParamSlot::param(BlockRef::Pitch, PitchParams::PITCH),
        ParamSlot::param(BlockRef::Pitch, PitchParams::FINE),
        ParamSlot::param(BlockRef::Pitch, PitchParams::STEAL),
        ParamSlot::param(BlockRef::Pitch, PitchParams::GLIDE_TIME),
        ParamSlot::param(BlockRef::Pitch, PitchParams::SNAP),
        EMPTY,
    ],
};

// ---------------------------------------------------------------------------
// Amp
// ---------------------------------------------------------------------------

/// AMP: the VCA's VEL and its low-pass gate, LPG · DECAY · STRIKE (ADR
/// 0195), then BASE, where the VCA's routes start (ADR 0292); last before
/// MOD on every Part chain; F is free. The sends are AMP › SENDS, the
/// mixer's own SENDS page.
pub static AMP: BlockDef = BlockDef {
    id: 9,
    name: "Amp",
    short: "AMP",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Out, OutParams::VCA_VEL),
        ParamSlot::param(BlockRef::Out, OutParams::LPG),
        ParamSlot::param(BlockRef::Out, OutParams::DECAY),
        ParamSlot::param(BlockRef::Out, OutParams::STRIKE),
        ParamSlot::param(BlockRef::Out, OutParams::VCA).with_label(&"BASE"),
        EMPTY,
    ],
};

/// AMP › STEREO (ADR 0294): PAN, each note's place, a knob and a
/// destination; WIDTH, the Part's side. Id 120: the next past REV ›
/// DUCK's 119.
pub static STEREO: BlockDef = BlockDef {
    id: 120,
    name: "Stereo",
    short: "STER",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Out, OutParams::PAN),
        ParamSlot::param(BlockRef::Out, OutParams::WIDTH),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// AMP › STEREO, then AMP › SENDS (ADR 0195): CHORUS · DELAY · REVERB, the
/// page the mixer opens on, so its cells keep one focus. DRUM's AMP has
/// GATE, then SENDS, in the same order: the voice's page, then the mix's.
pub(super) static AMP_SUB_PAGES: [&BlockDef; 2] = [&STEREO, &SENDS];

// ---------------------------------------------------------------------------
// Filter
// ---------------------------------------------------------------------------

/// FLT's front (ADR 0167): KIND · FX · Q or RES · MODE or VOICE · FX PLACE ·
/// FREQ or CUTOFF, the kind's words.
pub static FILTER: BlockDef = BlockDef {
    id: 10,
    name: "Filter",
    short: "FLT",
    layout: PageLayout::BigViz,
    viz: VizType::FilterResponse,
    params: [
        ParamSlot::param(BlockRef::Filter, FilterParams::KIND),
        ParamSlot::param(BlockRef::VoiceFx, VoiceFxParams::TYPE),
        ParamSlot::filter_panel(2),
        ParamSlot::filter_panel(0),
        ParamSlot::param(BlockRef::VoiceFx, VoiceFxParams::PLACE).with_label(&"FX PLACE"),
        ParamSlot::filter_panel(1),
    ],
};

/// FLT › MOD: the type's cells (filter-types spec § 2, § 3, ADR 0190): ENV AMT ·
/// KEYBOARD · FREQ MOD · FEEDBACK · RES MOD; F is SEM's
/// OUTPUT (ADR 0192), empty on the others. `short` is
/// "FMD" (filter mod), not "MOD": on the Algo map "MOD" would read as the
/// MOD node's own, and "FMOD" runs into the next node.
pub static FILTER_MOD: BlockDef = BlockDef {
    id: 59,
    name: "Filter Mod",
    short: "FMD",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::filter_panel(3),
        ParamSlot::filter_panel(4),
        ParamSlot::filter_panel(5),
        ParamSlot::filter_panel(6),
        ParamSlot::filter_panel(7),
        ParamSlot::filter_panel(8),
    ],
};

/// FLT › JACK (ADR 0190): the jacks, patching, not sound; FM3 IN in C and
/// QM IN in E, under FM3's and QM's encoders on FLT › MOD.
pub static FILTER_JACKS: BlockDef = BlockDef {
    id: 98,
    name: "Filter Jacks",
    short: "JACK",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        EMPTY,
        EMPTY,
        ParamSlot::filter_panel(10),
        EMPTY,
        ParamSlot::filter_panel(11),
        EMPTY,
    ],
};

/// FLT › FX (ADR 0155): INPUT (the filter's LEVEL), the FX TYPE's three
/// pots, MIX, and the chip's cell, STABILITY on the 2040 and LADDER (ADR
/// 0168). In DRV's freed id, so page memory doesn't grow.
pub static FILTER_FX: BlockDef = BlockDef {
    id: 8,
    name: "FX",
    short: "FX",
    layout: PageLayout::CellGrid,
    viz: VizType::FxCurve,
    params: [
        ParamSlot::param(BlockRef::Filter, FilterParams::LEVEL).with_label(&"INPUT"),
        ParamSlot::fx_panel(0),
        ParamSlot::fx_panel(1),
        ParamSlot::fx_panel(2),
        ParamSlot::param(BlockRef::VoiceFx, VoiceFxParams::MIX),
        ParamSlot::filter_panel(9),
    ],
};

pub(super) static FILTER_SUB_PAGES: [&BlockDef; 3] = [&FILTER_MOD, &FILTER_FX, &FILTER_JACKS];

// ---------------------------------------------------------------------------
// Modulators — envelopes, LFOs, etc.
// ---------------------------------------------------------------------------

const fn env_page(id: u16, name: &'static str, short: &'static str, s: EnvSlot) -> BlockDef {
    BlockDef {
        id,
        name,
        short,
        layout: PageLayout::BigViz,
        viz: VizType::Adsr,
        params: [
            ParamSlot::env_panel(s, 0),
            ParamSlot::env_panel(s, 1),
            ParamSlot::env_panel(s, 2),
            ParamSlot::env_panel(s, 3),
            ParamSlot::env_panel(s, 4),
            ParamSlot::env_panel(s, 5),
        ],
    }
}

/// E1: first of the MOD node's sub-list (id 11, once the amp envelope's page).
pub static ENVELOPE: BlockDef = env_page(11, "Env 1", "E1", EnvSlot::Env1);
pub static ENV_2: BlockDef = env_page(60, "Env 2", "E2", EnvSlot::Env2);
pub static ENV_3: BlockDef = env_page(61, "Env 3", "E3", EnvSlot::Env3);

const fn lfo_page(id: u16, name: &'static str, short: &'static str, s: LfoSlot) -> BlockDef {
    BlockDef {
        id,
        name,
        short,
        layout: PageLayout::CellGrid,
        viz: VizType::Lfo(s),
        params: [
            ParamSlot::lfo_panel(s, 0),
            ParamSlot::lfo_panel(s, 1),
            ParamSlot::lfo_panel(s, 2),
            ParamSlot::lfo_panel(s, 3),
            ParamSlot::lfo_panel(s, 4),
            ParamSlot::lfo_panel(s, 5),
        ],
    }
}

/// L1 (id 12, once the one LFO's page).
pub static LFO: BlockDef = lfo_page(12, "LFO 1", "L1", LfoSlot::Lfo1);
pub static LFO_2: BlockDef = lfo_page(64, "LFO 2", "L2", LfoSlot::Lfo2);
pub static LFO_3: BlockDef = lfo_page(65, "LFO 3", "L3", LfoSlot::Lfo3);

/// SPD: type A's SPEED and HOLD POSITION for the three ENV slots (spec § UI).
pub static ENV_SPEED: BlockDef = BlockDef {
    id: 62,
    name: "Env Speed",
    short: "SPD",
    // BigViz, as E1–E3: the three pill columns need the tall plot.
    layout: PageLayout::BigViz,
    viz: VizType::EnvSpeed,
    // A column per slot, under its pills: SPEED on top, HOLD below.
    params: [
        ParamSlot::param(BlockRef::Env(EnvSlot::Env1), EnvParams::SPEED).with_label(&"E1 SPEED"),
        ParamSlot::param(BlockRef::Env(EnvSlot::Env2), EnvParams::SPEED).with_label(&"E2 SPEED"),
        ParamSlot::param(BlockRef::Env(EnvSlot::Env3), EnvParams::SPEED).with_label(&"E3 SPEED"),
        ParamSlot::param(BlockRef::Env(EnvSlot::Env1), EnvParams::HOLD_POS).with_label(&"E1 HOLD"),
        ParamSlot::param(BlockRef::Env(EnvSlot::Env2), EnvParams::HOLD_POS).with_label(&"E2 HOLD"),
        ParamSlot::param(BlockRef::Env(EnvSlot::Env3), EnvParams::HOLD_POS).with_label(&"E3 HOLD"),
    ],
};

// ---------------------------------------------------------------------------
// Mod Matrix (new placeholder)
// ---------------------------------------------------------------------------

pub static MOD_MATRIX: BlockDef = BlockDef {
    id: 22,
    name: "Mod Matrix",
    short: "MTX",
    layout: PageLayout::Matrix,
    viz: VizType::None,
    params: [EMPTY; 6],
};

// ---------------------------------------------------------------------------
// Chain templates
// ---------------------------------------------------------------------------

/// Mod sources every Part voice produces, in `ModSource` order (spec § 2).
pub static PART_MOD_SOURCES: [&str; MAX_MOD_SOURCES] = {
    let mut tags = [""; MAX_MOD_SOURCES];
    let mut i = 0;
    while i < MAX_MOD_SOURCES {
        tags[i] = ModSource::ALL[i].tag();
        i += 1;
    }
    tags
};

/// The MOD node's sub-list after its home MTX (spec § UI).
pub(super) static MOD_SUB_PAGES: [&BlockDef; 7] =
    [&ENVELOPE, &ENV_2, &ENV_3, &ENV_SPEED, &LFO, &LFO_2, &LFO_3];
