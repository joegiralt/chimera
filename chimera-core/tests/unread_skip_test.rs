// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! ADR 0373: an ENV or LFO no route reads is not run, and a table
//! operator that can't sound takes no pitch, mip or gain. Stored Sounds
//! render bit for bit (the goldens and every factory Sound); these pin the
//! skips and the one place they show, a route or LEVEL added mid-note.

use chimera_core::dsp::engines::EngineCtx;
use chimera_core::dsp::modal::SymPool;
use chimera_core::dsp::modulator::EnvSlot;
use chimera_core::dsp::voice::Voice;
use chimera_core::instrument::LFO_VIEW;
use chimera_core::modulation::{FixedCol, ModSource, ModState};
use chimera_core::params::{EngineType, ParamSnapshot};
use chimera_core::project::PartId;
use chimera_core::source_table::GateView;
use chimera_core::{MidiNote, Velocity};
use chimera_hal::{BLOCK_SIZE, SAMPLE_RATE};

type Block = [f32; BLOCK_SIZE];

/// `blocks` of `voice` on `params`, `mods`; every block's bits.
fn run(voice: &mut Voice, params: &ParamSnapshot, mods: &ModState, blocks: usize) -> Vec<u32> {
    let mut pool = SymPool::boxed();
    let none = GateView::empty();
    let ctx = &mut EngineCtx {
        sym: &mut pool,
        streams: None,
        src: &none,
        part: PartId::ALL[0],
        tune: 0.0,
    };
    let mut out = Vec::new();
    for _ in 0..blocks {
        let mut block: Block = [0.0; BLOCK_SIZE];
        voice.render(&mut block, params, mods, ctx);
        out.extend(block.iter().map(|sample| sample.to_bits()));
    }
    out
}

fn started(params: &ParamSnapshot) -> Voice {
    let mut pool = SymPool::boxed();
    let none = GateView::empty();
    let ctx = &mut EngineCtx {
        sym: &mut pool,
        streams: None,
        src: &none,
        part: PartId::ALL[0],
        tune: 0.0,
    };
    let mut voice = Voice::new(SAMPLE_RATE);
    voice.note_on(
        MidiNote::new(48).unwrap(),
        Velocity::DEFAULT,
        params,
        None,
        ctx,
    );
    voice
}

fn env1_on_vca() -> ModState {
    let mut mods = ModState::with_sources(8);
    assert!(
        mods.set_route_addr(ModSource::Env1.index(), FixedCol::Vca.addr(), 127),
        "ENV1 into VCA refused"
    );
    mods
}

#[test]
fn an_env_no_route_reads_holds_its_note_on_state() {
    let params = ParamSnapshot::for_engine(EngineType::Algo);
    let mut voice = started(&params);
    run(&mut voice, &params, &ModState::with_sources(8), 20);
    assert_eq!(voice.env_output(EnvSlot::Env1), 0.0);
    // Read, it runs.
    let mut read = started(&params);
    run(&mut read, &params, &env1_on_vca(), 20);
    assert!(
        read.env_output(EnvSlot::Env1) > 0.0,
        "a read ENV1 didn't run"
    );
}

/// The edge (ADR 0373): a route added mid-note starts its ENV from the
/// note-on, as a voice routed from the start played its first block.
#[test]
fn a_route_added_mid_note_starts_its_env_at_the_note_on() {
    let params = ParamSnapshot::for_engine(EngineType::Algo);
    let mods = env1_on_vca();
    let mut fresh = started(&params);
    run(&mut fresh, &params, &mods, 1);
    let mut late = started(&params);
    run(&mut late, &params, &ModState::with_sources(8), 30);
    run(&mut late, &params, &mods, 1);
    assert_eq!(
        late.env_output(EnvSlot::Env1).to_bits(),
        fresh.env_output(EnvSlot::Env1).to_bits()
    );
}

/// The LFO page's Part runs its LFOs for the playhead; no LFO it runs
/// that no route reads reaches the sound.
#[test]
fn the_lfo_page_never_moves_the_sound() {
    let params = ParamSnapshot::for_engine(EngineType::Algo);
    let mods = env1_on_vca();
    LFO_VIEW.watch(None);
    let mut hidden = started(&params);
    let quiet = run(&mut hidden, &params, &mods, 40);
    LFO_VIEW.watch(Some(0));
    let mut watched = started(&params);
    let shown = run(&mut watched, &params, &mods, 40);
    LFO_VIEW.watch(None);
    assert_eq!(quiet, shown);
    // The watched Part's LFOs ran for its playhead; the hidden one's held.
    assert_eq!(
        hidden.lfo_view_phases(),
        [0.0; 3],
        "an unread LFO ran unwatched"
    );
    assert!(
        watched.lfo_view_phases().iter().all(|&phase| phase > 0.0),
        "the LFO page's playheads held: {:?}",
        watched.lfo_view_phases()
    );
}
