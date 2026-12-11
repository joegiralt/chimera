// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::EMPTY;
use crate::addr::BlockRef;
use crate::part::PartParams;
use crate::ui::block_def::{BlockDef, ParamSlot, VizType};
use crate::ui::midi_settings::MidiSettings;
use crate::ui::page::{PageLayout, ValFmt};
use crate::ui::theme_settings::ThemeSettings;

// ---------------------------------------------------------------------------
// SETTINGS leaf pages (`ui::settings::leaves` chains them)
// ---------------------------------------------------------------------------

pub static SYS_TUNING: BlockDef = BlockDef {
    id: 32,
    name: "Tuning",
    short: "TUN",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Midi, MidiSettings::TUNE),
        // The active Part's, as LIVE SNAP's cells are (ADR 0240).
        ParamSlot::param(BlockRef::Part, PartParams::TUNING),
        ParamSlot::param(BlockRef::Part, PartParams::MAPPING),
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

pub static SYS_THEME: BlockDef = BlockDef {
    id: 33,
    name: "Theme",
    short: "THM",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    // Held by `UiState`, not a Sound (`ui::theme_settings`).
    params: [
        ParamSlot::param(BlockRef::Theme, ThemeSettings::BRIGHT),
        ParamSlot::param(BlockRef::Theme, ThemeSettings::GAMMA),
        ParamSlot::param(BlockRef::Theme, ThemeSettings::ACCENT),
        ParamSlot::param(BlockRef::Theme, ThemeSettings::BLACK),
        ParamSlot::param(BlockRef::Theme, ThemeSettings::HINTS),
        ParamSlot::param(BlockRef::Theme, ThemeSettings::INVERT),
    ],
};

/// SETTINGS › PERSONALIZE › SCREENSAVER: the idle time, one cell. Held in
/// the THEME block (`ui::theme_settings`), stored in SYSTEM with it.
pub static SYS_SAVER: BlockDef = BlockDef {
    id: 99,
    name: "Screensaver",
    short: "SAV",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Theme, ThemeSettings::SAVER),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// SETTINGS › PERSONALIZE › CHAIN MAP: PAGES, how the map shows a node's
/// sub-pages (ADR 0145). Held in the THEME block, stored in SYSTEM with it.
pub static SYS_MAP: BlockDef = BlockDef {
    id: 108,
    name: "Chain Map",
    short: "MAP",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Theme, ThemeSettings::PAGES),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// SETTINGS › PERSONALIZE › TEXT SIZE: SIZE, how large the reading text
/// draws (ADR 0154). Held in the THEME block, stored in SYSTEM with it.
pub static SYS_TEXT: BlockDef = BlockDef {
    id: 109,
    name: "Text Size",
    short: "TXT",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Theme, ThemeSettings::TEXT),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// SETTINGS › PERSONALIZE › ALGO PAGES: FIRST, which of ALGO's views OSC
/// opens on (ADR 0300). Held in the THEME block, stored in SYSTEM with it.
pub static SYS_ALGO_PAGES: BlockDef = BlockDef {
    id: 121,
    name: "Algo Pages",
    short: "ALG",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Theme, ThemeSettings::ALGO_FIRST),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// SETTINGS › PERSONALIZE › CAMERA: the panel's refresh for filming it
/// (ADR 0391). Held in the THEME block, stored in SYSTEM with it.
pub static SYS_CAMERA: BlockDef = BlockDef {
    // Never used before: the new top, one more focus slot (`MAX_PAGES`).
    id: 122,
    name: "Camera",
    short: "CAM",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Theme, ThemeSettings::CAMERA),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// SETTINGS › PERSONALIZE › PAD FOLLOW: whether a live hit moves KIT's pad
/// (ADR 0268). Held in the THEME block, stored in SYSTEM with it.
pub static SYS_FOLLOW: BlockDef = BlockDef {
    id: 116,
    name: "Pad Follow",
    short: "FOL",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Theme, ThemeSettings::FOLLOW),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// SYSTEM › PUSH ENCODERS: the control board's encoders push (ADR 0140).
pub static SYS_PUSH: BlockDef = BlockDef {
    id: 107,
    name: "Push Encoders",
    short: "PSH",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Midi, MidiSettings::PUSH),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// MIDI CONFIG › ECHO: DIN OUT's master switch (spec § 8.4), and PARAM
/// OUT, each panel edit's NRPN (ADR 0258).
pub static SYS_ECHO: BlockDef = BlockDef {
    // Never used before, and below the top: the focus table keeps its
    // size (`MAX_PAGES`).
    id: 63,
    name: "Echo",
    short: "ECH",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Midi, MidiSettings::ECHO),
        ParamSlot::param(BlockRef::Midi, MidiSettings::PARAM_OUT),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

/// MIDI CONFIG › MPE: the lower and upper zones' member channels and
/// their bend (ADR 0252).
pub static SYS_MPE: BlockDef = BlockDef {
    // Never used before: the new top, one more focus slot (`MAX_PAGES`).
    id: 113,
    name: "MPE",
    short: "MPE",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    params: [
        ParamSlot::param(BlockRef::Midi, MidiSettings::LOWER),
        ParamSlot::param(BlockRef::Midi, MidiSettings::LOWER_BEND),
        ParamSlot::param(BlockRef::Midi, MidiSettings::UPPER),
        ParamSlot::param(BlockRef::Midi, MidiSettings::UPPER_BEND),
        EMPTY,
        EMPTY,
    ],
};

/// MIDI CONFIG › SYNC: who drives ORBIT's transport (ADR 0080), and
/// PROGRAM IN, whether a program change loads a Sound (ADR 0224).
pub static SYS_SYNC: BlockDef = BlockDef {
    id: 86,
    name: "Sync",
    short: "SYN",
    layout: PageLayout::CellGrid,
    viz: VizType::None,
    // Held by `UiState` and stored in SYSTEM (`ui::midi_settings`).
    params: [
        ParamSlot::param(BlockRef::Midi, MidiSettings::SYNC),
        // private #515: whether a program change loads a Sound (ADR 0224).
        ParamSlot::param(BlockRef::Midi, MidiSettings::PROGRAM_IN),
        EMPTY,
        EMPTY,
        EMPTY,
        EMPTY,
    ],
};

pub static SYS_ABOUT: BlockDef = BlockDef {
    id: 35, // 34, SYSTEM's old UPDATES page, is retired: never reuse it.
    name: "About",
    short: "ABT",
    layout: PageLayout::BigViz,
    viz: VizType::About,
    // Read-only: `about_page` fills them.
    params: [
        ParamSlot::legacy(&"VERSION", &ValFmt::Int(0)),
        ParamSlot::legacy(&"BUILD", &ValFmt::Int(0)),
        ParamSlot::legacy(&"CHIP", &ValFmt::Int(0)),
        ParamSlot::legacy(&"CLOCK", &ValFmt::Int(0)),
        ParamSlot::legacy(&"RESET", &ValFmt::Int(0)),
        ParamSlot::legacy(&"CARD", &ValFmt::Int(0)),
    ],
};

pub static SYS_AUDIO: BlockDef = BlockDef {
    id: 41,
    name: "Audio",
    short: "AUD",
    layout: PageLayout::CellGrid,
    viz: VizType::AudioStats,
    params: [
        ParamSlot::legacy(&"LOAD", &ValFmt::Int(0)),
        ParamSlot::legacy(&"PEAK", &ValFmt::Int(0)),
        ParamSlot::legacy(&"OVER", &ValFmt::Int(0)),
        ParamSlot::legacy(&"DROPS", &ValFmt::Int(0)),
        ParamSlot::legacy(&"DESYNC", &ValFmt::Int(0)),
        ParamSlot::legacy(&"STACK", &ValFmt::Int(0)),
    ],
};

/// PROJECT › POOL: the pool's breakdown (ADR 0087).
pub static SYS_POOL: BlockDef = BlockDef {
    id: 92,
    name: "Pool",
    short: "POL",
    layout: PageLayout::CellGrid,
    viz: VizType::Pool,
    // Read-only: `pool_page` fills them.
    params: [
        ParamSlot::legacy(&"SOUNDS", &ValFmt::Int(0)),
        ParamSlot::legacy(&"SOURCES", &ValFmt::Int(0)),
        ParamSlot::legacy(&"FREE", &ValFmt::Int(0)),
        ParamSlot::legacy(&"PENDING", &ValFmt::Int(0)),
        EMPTY,
        EMPTY,
    ],
};
