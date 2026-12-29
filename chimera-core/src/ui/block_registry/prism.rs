// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM's chain: TONES · FLT · AMP · MOD (PRISM plan Task 7). TONES'
//! pages edit the selected tone (`SlotBinding::SelectedTone`), MIX + MINUS
//! / PLUS stepping it A to D and ALL (`ui::prism`). Bank 2's: `bank2.x` links this module there,
//! and bank 1 reaches the chain only through the UI door
//! (`notes::Ask::Chain`); closed, a PRISM Part is on
//! `block_registry::PRISM_CLOSED_CHAIN`.

use super::EMPTY;
use super::voice::{
    AMP, AMP_SUB_PAGES, FILTER, FILTER_SUB_PAGES, MOD_MATRIX, MOD_SUB_PAGES, PART_MOD_SOURCES,
};
use crate::block::ParamId;
use crate::dsp::prism::params::{ModParams, ToneParams};
use crate::ui::block_def::{BlockDef, ChainBlock, ChainDef2, Half, ParamSlot, VizType};
use crate::ui::nav::Bank2Chain;
use crate::ui::page::PageLayout;
use crate::ui::prism::PrismCell;
use crate::ui::prism::picture::{LfoPick, PrismPicture};

const fn tone(id: ParamId) -> ParamSlot {
    ParamSlot::selected_tone(id, Half::Tone)
}

const fn tmod(id: ParamId) -> ParamSlot {
    ParamSlot::selected_tone(id, Half::Mod)
}

/// Each page's name then short, in page order, and the node's map label
/// last. Read only at compile time: the bytes reach the build through
/// `WORDS` alone, a named static `bank2.x` places with the pages (a
/// literal would be bank 1's unnamed rodata).
const TEXT: [&str; 21] = [
    "Tones",
    "HOME",
    "Tone Wave",
    "WAVE",
    "Tone Pitch",
    "PITCH",
    "Tone Filter",
    "FILTER",
    "Tone Amp",
    "AMP",
    "Tone LFO 1",
    "L1",
    "Tone LFO 2",
    "L2",
    "Tone F.Env",
    "F.ENV",
    "Tone LFO Fade",
    "FADE",
    "TONES",
    "TONE",
    "FAMILY",
];

/// Word `at` of `TEXT`, or "" past its end.
const fn text(at: usize) -> &'static str {
    if at >= TEXT.len() {
        return "";
    }
    match TEXT.split_at(at).1.split_first() {
        Some((first, _)) => first,
        None => "",
    }
}

/// Where word `word` starts in `WORDS`: the lengths before it.
const fn start(word: usize) -> usize {
    let (mut at, mut before) = (0, 0);
    while before < word {
        at += text(before).len();
        before += 1;
    }
    at
}

const LEN: usize = start(TEXT.len());

/// `TEXT` end to end.
const fn joined() -> [u8; LEN] {
    let mut out = [0u8; LEN];
    let mut word = 0;
    while word < TEXT.len() {
        let bytes = text(word).as_bytes();
        let (_, tail) = out.split_at_mut(start(word));
        tail.split_at_mut(bytes.len()).0.copy_from_slice(bytes);
        word += 1;
    }
    out
}

static WORDS: [u8; LEN] = joined();

/// Word `at`, cut from `WORDS` where `TEXT` puts it.
const fn word(at: usize) -> &'static str {
    let (_, tail) = WORDS.split_at(start(at));
    let (bytes, _) = tail.split_at(text(at).len());
    match core::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => "",
    }
}

/// Tone page `at` (its place in `TEXT`): six cells under `picture` in
/// the cell grid's band. Ids 123 on: past the focus table's last.
const fn page(id: u16, at: usize, picture: PrismPicture, params: [ParamSlot; 6]) -> BlockDef {
    BlockDef {
        id,
        name: word(2 * at),
        short: word(2 * at + 1),
        layout: PageLayout::CellGrid,
        viz: VizType::Prism(picture),
        params,
    }
}

/// `page`, its picture tall (HOME, WAVE, F.ENV): no focus band.
const fn tall(id: u16, at: usize, picture: PrismPicture, params: [ParamSlot; 6]) -> BlockDef {
    BlockDef {
        layout: PageLayout::BigViz,
        ..page(id, at, picture, params)
    }
}

/// TONE's label.
static TONE: &str = word(19);

/// FAMILY's label: OFF (the tone off) or the wave's family.
static FAMILY: &str = word(20);

/// WAVE's label: the WAVE page's short name.
static WAVE: &str = word(3);

/// HOME: which tone, its wave, level, key range and place.
pub static PRISM_HOME: BlockDef = tall(
    123,
    0,
    PrismPicture::Home,
    [
        ParamSlot::prism(PrismCell::Tone, &TONE),
        ParamSlot::prism(PrismCell::Wave, &WAVE),
        tone(ToneParams::LEVEL),
        tone(ToneParams::LOW),
        tone(ToneParams::HIGH),
        tone(ToneParams::PAN),
    ],
);

/// WAVE: the tone's family (OFF its switch), wave and pitch.
pub static PRISM_WAVE: BlockDef = tall(
    124,
    1,
    PrismPicture::Wave,
    [
        ParamSlot::prism(PrismCell::Family, &FAMILY),
        ParamSlot::prism(PrismCell::Wave, &WAVE),
        tone(ToneParams::COARSE),
        tone(ToneParams::FINE),
        tone(ToneParams::KEYF),
        tone(ToneParams::RAND),
    ],
);

/// PITCH: the three-stage pitch envelope.
pub static PRISM_PITCH: BlockDef = page(
    125,
    2,
    PrismPicture::Pitch,
    [
        tmod(ModParams::P_START),
        tmod(ModParams::P_T1),
        tmod(ModParams::P_MID),
        tmod(ModParams::P_T2),
        tmod(ModParams::P_T3),
        tmod(ModParams::P_DEPTH),
    ],
);

/// FILTER: the tone's own SVF.
pub static PRISM_FILTER: BlockDef = page(
    126,
    3,
    PrismPicture::Filter,
    [
        tone(ToneParams::F_MODE),
        tone(ToneParams::CUTOFF),
        tone(ToneParams::RESO),
        tone(ToneParams::F_KEYF),
        tone(ToneParams::F_VEL),
        tone(ToneParams::F_ENV),
    ],
);

/// AMP: the amp envelope, velocity and key bias.
pub static PRISM_AMP: BlockDef = page(
    127,
    4,
    PrismPicture::Amp,
    [
        tone(ToneParams::A_ATK),
        tone(ToneParams::A_DEC),
        tone(ToneParams::A_SUS),
        tone(ToneParams::A_REL),
        tone(ToneParams::A_VEL),
        tone(ToneParams::A_KEYB),
    ],
);

/// L1 and L2: an LFO's shape, rate, delay and depths.
pub static PRISM_L1: BlockDef = page(
    128,
    5,
    PrismPicture::Lfo(LfoPick::L1),
    [
        tmod(ModParams::L1_SHAPE),
        tmod(ModParams::L1_RATE),
        tmod(ModParams::L1_DELAY),
        tmod(ModParams::L1_PITCH),
        tmod(ModParams::L1_FILTER),
        tmod(ModParams::L1_AMP),
    ],
);

pub static PRISM_L2: BlockDef = page(
    129,
    6,
    PrismPicture::Lfo(LfoPick::L2),
    [
        tmod(ModParams::L2_SHAPE),
        tmod(ModParams::L2_RATE),
        tmod(ModParams::L2_DELAY),
        tmod(ModParams::L2_PITCH),
        tmod(ModParams::L2_FILTER),
        tmod(ModParams::L2_AMP),
    ],
);

/// F.ENV: the filter envelope whose depth is FILTER's F.ENV.
pub static PRISM_FENV: BlockDef = tall(
    130,
    7,
    PrismPicture::FilterEnv,
    [
        tmod(ModParams::F_ATK),
        tmod(ModParams::F_DEC),
        tmod(ModParams::F_SUS),
        tmod(ModParams::F_REL),
        EMPTY,
        EMPTY,
    ],
);

/// FADE: both LFOs' fade-in and key trigger.
pub static PRISM_FADE: BlockDef = page(
    131,
    8,
    PrismPicture::Fade,
    [
        tmod(ModParams::L1_FADE),
        tmod(ModParams::L1_KEYTRIG),
        tmod(ModParams::L2_FADE),
        tmod(ModParams::L2_KEYTRIG),
        EMPTY,
        EMPTY,
    ],
);

static TONE_SUB_PAGES: [&BlockDef; 8] = [
    &PRISM_WAVE,
    &PRISM_PITCH,
    &PRISM_FILTER,
    &PRISM_AMP,
    &PRISM_L1,
    &PRISM_L2,
    &PRISM_FENV,
    &PRISM_FADE,
];

static PRISM_BLOCKS: [ChainBlock; 4] = [
    ChainBlock {
        def: &PRISM_HOME,
        sub_pages: &TONE_SUB_PAGES,
        map: Some(word(18)),
    },
    ChainBlock::with_subs(&FILTER, &FILTER_SUB_PAGES),
    ChainBlock::with_subs(&AMP, &AMP_SUB_PAGES),
    ChainBlock {
        def: &MOD_MATRIX,
        sub_pages: &MOD_SUB_PAGES,
        map: Some("MOD"),
    },
];

pub static PRISM_CHAIN: ChainDef2 =
    ChainDef2::new("PRISM", &PRISM_BLOCKS, &PART_MOD_SOURCES).with_home_def(&PRISM_HOME);

/// The chain bank 1 asks for through the UI door (`notes::Ask::Chain`).
pub(crate) fn chain_of(which: Bank2Chain) -> &'static ChainDef2 {
    match which {
        Bank2Chain::AlgoOps => crate::ui::notes::ops_chain(false),
        Bank2Chain::AlgoOpsFormant => crate::ui::notes::ops_chain(true),
        Bank2Chain::Prism => &PRISM_CHAIN,
    }
}
