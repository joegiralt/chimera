// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Focus glyphs: each param's hand-assigned gauge, the focus band's
//! dispatch, the UI clock and DEMO's glyph pages.

#[path = "../screen/mod.rs"]
mod screen;

use chimera_core::addr::{BlockRef, Op, ParamAddr};
use chimera_core::block::{ParamSpec, Smoothing, ValFmt};
use chimera_core::dsp::algo::kinds::OpKind;
use chimera_core::dsp::algo::params::AlgoOpParams;
use chimera_core::dsp::algo::waves::{WAVE_COUNT, WAVE_LEN, WaveId};
use chimera_core::dsp::lfo::LfoParams;
use chimera_core::dsp::modal::{MODEL_NAMES, ModalParams};
use chimera_core::dsp::modulator::LfoSlot;
use chimera_core::modulation::ModSource;
use chimera_core::params::OutParams;
use chimera_core::project::PartId;
use chimera_core::ui::UiState;
use chimera_core::ui::animation::UiTick;
use chimera_core::ui::block_def::{BlockDef, slot_addr};
use chimera_core::ui::block_registry as reg;
use chimera_core::ui::glyph::{
    Accidental, Braid, CompositeId, FocusGlyph, Gauge, Reads, Rings, StaffNote, VaGlyph, VaOsc,
    anim_key, gauge, kind_trace, wave_trace,
};
use chimera_core::ui::page::{PageId, PageKey, PageLayout};
use chimera_core::ui::region::{RegionData, RegionKind};
use chimera_core::ui::view::{SlotCtx, View, view};
use chimera_core::ui::{draw, theme};
use chimera_hal::{ButtonId, EncoderId};
use screen::*;

mod anim;
mod assign;
mod braid;
mod composite;
mod cube;
mod pages;
mod rings;
mod wave_glyphs;

const NONE: FocusGlyph = FocusGlyph::None;
const RINGS: FocusGlyph = FocusGlyph::Composite(CompositeId::DelayRings);
const CUBE: FocusGlyph = FocusGlyph::Composite(CompositeId::Reverb);

fn render_dirty_ui(ui: &mut UiState) {
    let mut fb = Fb::new();
    ui.render_dirty_with_scope(
        &mut fb,
        &chimera_core::ui::perf::PerfStats::zero(),
        &scope_fixture(),
    );
}

fn to_demo(ui: &mut UiState, def: &'static BlockDef) {
    let node = reg::DEMO_BLOCKS
        .iter()
        .position(|b| core::ptr::eq(b.def, def))
        .expect("a DEMO page");
    screen::to_demo(ui, node);
    assert!(core::ptr::eq(ui.page_def(), def));
}

fn focus_key(ui: &mut UiState) -> Option<RegionData> {
    render_dirty_ui(ui);
    ui.drawn_key(RegionKind::Focus)
}
/// The arc's track at 12:00: lit on an ARC band, ground on a NONE band.
fn arc_top(fb: &Fb) -> embedded_graphics::pixelcolor::Rgb565 {
    fb.at(theme::ARC_CX, theme::ARC_CY - theme::ARC_R)
}

/// MODE I+II, DEPTH up, MIX up, `slot` focused.
fn braid_ui(slot: EncoderId) -> UiState {
    let mut ui = UiState::new();
    to_demo(&mut ui, &reg::DEMO_GLYPH_BRAID);
    feed(&mut ui, Input::turn(EncoderId::A, 2));
    feed(&mut ui, Input::turn(EncoderId::C, 30));
    feed(&mut ui, Input::turn(EncoderId::D, 60));
    // Focus `slot` without moving it.
    feed(&mut ui, Input::turn(slot, -1));
    feed(&mut ui, Input::turn(slot, 1));
    settle(&mut ui);
    ui
}

/// Every value a composite's param can show, as the focus band writes it.
fn value_texts(spec: &ParamSpec) -> Vec<String> {
    match spec.fmt {
        ValFmt::Names(names) => names.iter().map(|n| n.to_string()).collect(),
        fmt => (0..=128)
            .map(|i| {
                let mut buf = chimera_core::ui::fmt::FmtBuf::new();
                chimera_core::ui::fmt::fmt_val(&mut buf, i as f32 / 128.0, fmt);
                buf.as_str().to_string()
            })
            .collect(),
    }
}

const SIX: [EncoderId; 6] = [
    EncoderId::A,
    EncoderId::B,
    EncoderId::C,
    EncoderId::D,
    EncoderId::E,
    EncoderId::F,
];

/// FDBK and MIX up, MECH and SAT up a little, `slot` focused.
fn rings_ui(slot: EncoderId) -> UiState {
    let mut ui = UiState::new();
    to_demo(&mut ui, &reg::DEMO_GLYPH_RINGS);
    feed(&mut ui, Input::turn(EncoderId::B, 40));
    feed(&mut ui, Input::turn(EncoderId::D, 64));
    feed(&mut ui, Input::turn(EncoderId::E, 20));
    feed(&mut ui, Input::turn(EncoderId::F, 30));
    feed(&mut ui, Input::turn(slot, -1));
    feed(&mut ui, Input::turn(slot, 1));
    settle(&mut ui);
    ui
}

/// MIX and SMEAR up a little, DAMP up, `slot` focused.
fn cube_ui(slot: EncoderId) -> UiState {
    let mut ui = UiState::new();
    to_demo(&mut ui, &reg::DEMO_GLYPH_CUBE);
    feed(&mut ui, Input::turn(EncoderId::C, 30));
    feed(&mut ui, Input::turn(EncoderId::D, 64));
    feed(&mut ui, Input::turn(EncoderId::E, 20));
    feed(&mut ui, Input::turn(slot, -1));
    feed(&mut ui, Input::turn(slot, 1));
    settle(&mut ui);
    ui
}
