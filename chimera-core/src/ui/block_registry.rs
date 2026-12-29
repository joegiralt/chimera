// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::ui::block_def::{ChainBlock, ChainDef2, ParamSlot};
use crate::ui::settings::leaves::{
    ABOUT_LEAF, AUDIO_LOAD_LEAF, CHANNELS_LEAF, ECHO_LEAF, FOLLOW_LEAF, LIVE_SNAP_LEAF, MAP_LEAF,
    MPE_LEAF, OUTPUTS_LEAF, OnePage, POOL_LEAF, PUSH_LEAF, RANDOM_LEAF, SAVER_LEAF, SYNC_LEAF,
    TEXT_LEAF, THEME_LEAF, TUNING_LEAF,
};

mod algo;
#[cfg(any(debug_assertions, feature = "test-support"))]
mod demo;
mod drum;
mod fx;
mod mixer;
mod modal;
mod prism;
mod sys;
mod tape;
mod va;
mod voice;

pub use algo::*;
#[cfg(any(debug_assertions, feature = "test-support"))]
pub use demo::*;
pub use drum::*;
pub use fx::*;
pub use mixer::*;
pub use modal::*;
pub use prism::*;
pub use sys::*;
pub use tape::*;
pub use va::*;
pub use voice::*;

const EMPTY: ParamSlot = ParamSlot::EMPTY;

pub use crate::ui::op_page::ALGO_OP_PAGES;

/// PRISM's chain while bank 2 is closed: FLT · AMP · MOD, the Sound's
/// pages, its TONES pages being bank 2's (`prism::PRISM_CHAIN`); the
/// header says UPDATE (`bank2::closed_part`). Bank 1's, outside `prism`.
static PRISM_CLOSED_BLOCKS: [ChainBlock; 3] = [
    ChainBlock::with_subs(&FILTER, &voice::FILTER_SUB_PAGES),
    ChainBlock::with_subs(&AMP, &voice::AMP_SUB_PAGES),
    ChainBlock {
        def: &MOD_MATRIX,
        sub_pages: &voice::MOD_SUB_PAGES,
        map: Some("MOD"),
    },
];

pub static PRISM_CLOSED_CHAIN: ChainDef2 =
    ChainDef2::new("PRISM", &PRISM_CLOSED_BLOCKS, &PART_MOD_SOURCES).with_home_def(&FILTER);

/// The chains besides DEMO's leaves.
const FIXED: [&ChainDef2; 29 + cfg!(feature = "usb-audio") as usize] = [
    &ALGO_CHAIN,
    &ALGO_FORMANT_CHAIN,
    &MODAL_PLUCK_CHAIN,
    &TAPE_CHAIN,
    &VA_CHAIN,
    &DRUM_CHAIN,
    &PRISM_CHAIN,
    &MIXER_CHANNEL_CHAIN,
    CHANNELS_LEAF.chain(),
    super::settings::leaves::CONTROL_LEAF.chain(),
    SYNC_LEAF.chain(),
    ECHO_LEAF.chain(),
    MPE_LEAF.chain(),
    OUTPUTS_LEAF.chain(),
    #[cfg(feature = "usb-audio")]
    super::settings::leaves::USB_AUDIO_LEAF.chain(),
    TUNING_LEAF.chain(),
    THEME_LEAF.chain(),
    SAVER_LEAF.chain(),
    MAP_LEAF.chain(),
    TEXT_LEAF.chain(),
    FOLLOW_LEAF.chain(),
    super::settings::leaves::ALGO_PAGES_LEAF.chain(),
    super::settings::leaves::CAMERA_LEAF.chain(),
    PUSH_LEAF.chain(),
    ABOUT_LEAF.chain(),
    AUDIO_LOAD_LEAF.chain(),
    POOL_LEAF.chain(),
    LIVE_SNAP_LEAF.chain(),
    RANDOM_LEAF.chain(),
    &crate::ui::orbit::ORBIT_CHAIN,
];

/// `ALL_CHAINS`' tail: DEMO's leaves where the tree has them, debug
/// builds and tests.
#[cfg(any(debug_assertions, feature = "test-support"))]
const DEMO_TAIL: &[OnePage] = &super::settings::leaves::DEMO_LEAVES;
#[cfg(not(any(debug_assertions, feature = "test-support")))]
const DEMO_TAIL: &[OnePage] = &[];

/// Every chain, for whole-registry checks (unique ids, the focus table):
/// `FIXED`, then DEMO's leaves.
pub static ALL_CHAINS: [&ChainDef2; FIXED.len() + DEMO_TAIL.len()] = {
    let mut a = [FIXED[0]; FIXED.len() + DEMO_TAIL.len()];
    let mut i = 0;
    while i < a.len() {
        a[i] = if i < FIXED.len() {
            FIXED[i]
        } else {
            DEMO_TAIL[i - FIXED.len()].chain()
        };
        i += 1;
    }
    a
};
