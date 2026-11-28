// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The FLT pages are honest (filter-routing spec § Tests "Knobs are
//! honest", "Route knobs").
#[path = "../common/mod.rs"]
mod common;
use chimera_core::project::PartId;
use chimera_core::ui::animation::UiTick;
use common::Rig;

#[path = "../screen/mod.rs"]
mod screen;

use chimera_core::addr::{BlockRef, ParamAddr};
use chimera_core::dsp::algo::waves::WaveId;
use chimera_core::modulation::{FixedCol, MAX_MOD_DESTS, ModSource};
use chimera_core::params::EngineType;
use chimera_core::params::FilterParams;
use chimera_core::ui::block_registry::FILTER;
use chimera_core::ui::nav::chain_def_for;
use chimera_core::ui::renderer::amount_of;
use chimera_core::ui::{PrimeStatus, UiState};
use chimera_core::{MidiNote, Velocity};
use chimera_hal::{BLOCK_SIZE, ButtonId, EncoderId};
use screen::*;

const CUTOFF: ParamAddr = ParamAddr::new(BlockRef::Filter, FilterParams::CUTOFF);

fn flt_node(ct: EngineType) -> usize {
    chain_def_for(ct)
        .blocks
        .iter()
        .position(|b| b.def.id == FILTER.id)
        .expect("FLT is on every Part chain")
}

/// Part 1 on `ct`'s init Sound with a held saw worth filtering, on FLT.
fn on_flt(ct: EngineType) -> UiState {
    let mut ui = crate::screen::stack_ui();
    load_init(&mut ui, ct);
    let p = ui.params_mut();
    p.filter.cutoff = 2000.0;
    p.lfos[0].depth = 1.0; // INIT's is the wheel, at rest
    p.algo
        .try_set_kind(
            0,
            chimera_core::dsp::algo::kinds::OpKind::Table(WaveId::SAW),
        )
        .unwrap();
    for _ in 0..flt_node(ct) {
        feed(&mut ui, Input::press(ButtonId::Plus));
    }
    ui
}

/// Part 1 left and entered again, on its home: B2 and B1 keep the page
/// (private #957), MINUS walks back to the first node.
fn part_1_home(ui: &mut UiState) {
    feed(ui, Input::press(ButtonId::B2));
    feed(ui, Input::press(ButtonId::B1));
    for _ in 0..8 {
        feed(ui, Input::press(ButtonId::Minus));
    }
    let p = PartId::ALL[0];
    let engine = ui.project().part(p).sound.engine();
    assert_eq!(
        ui.location(),
        chimera_core::ui::nav::Location::part_home(p, engine)
    );
}

/// Back to FLT (Part 1's home, then PLUS), or on to FLT › MOD with `sub`.
fn back_to_flt(ui: &mut UiState, sub: bool) {
    part_1_home(ui);
    for _ in 0..flt_node(EngineType::Algo) {
        feed(ui, Input::press(ButtonId::Plus));
    }
    if sub {
        feed(ui, Input::press(ButtonId::Edit));
    }
}

/// `back_to_flt`, then down to FLT › JACK (MOD, FX, JACK).
fn to_jacks(ui: &mut UiState) {
    back_to_flt(ui, true);
    feed(ui, Input::press(ButtonId::Edit));
    feed(ui, Input::press(ButtonId::Edit));
}

use chimera_core::block::Block;
use chimera_core::dsp::filter::{FilterKind, FilterMode, kind_change};
use chimera_core::params::FILTER_SPECS;
use chimera_core::ui::filter_panel::{self, PanelTarget};

// ── Task 12: the jacks, the per-type panels, FM3 and QM as cell views ──

use chimera_core::preset::Sound;
use chimera_core::taps::Jack;
use chimera_core::ui::block_registry::FILTER_MOD;
use chimera_core::ui::filter_panel::{
    JackSlot, RouteView, jack_amount, keybd_step, knob, repatch, route_amount, set_jack_amount,
};
use chimera_core::ui::mod_grid::{self, MatrixState};

mod clicks;
mod jacks;
mod kinds;
mod knobs;
mod labels;
mod matrix;
mod panels;
