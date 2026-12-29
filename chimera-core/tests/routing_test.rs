// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The matrix's eight sources (filter-routing spec § 2).
mod common;
use common::Rig;

use chimera_core::addr::{BlockRef, ParamAddr};
use chimera_core::modulation::{ModSource, ModState, note_source};
use chimera_core::params::{EngineType, FilterParams, ParamSnapshot};
use chimera_core::ui::block_registry::PART_MOD_SOURCES;
use chimera_core::ui::nav::chain_def_for;
use chimera_core::{MidiNote, Velocity};
use chimera_hal::BLOCK_SIZE;

const CUTOFF: ParamAddr = ParamAddr::new(BlockRef::Filter, FilterParams::CUTOFF);

#[test]
fn sources_are_in_spec_order() {
    let tags = [
        "ENV1", "LFO1", "ENV2", "ENV3", "LFO2", "LFO3", "VELO", "NOTE", "WHEEL", "PRESS", "SLIDE",
    ];
    for (i, s) in ModSource::ALL.iter().enumerate() {
        assert_eq!(s.index(), i);
        assert_eq!(s.tag(), tags[i]);
        // The row label's column holds five.
        assert!(s.tag().len() <= 5);
    }
    assert_eq!(PART_MOD_SOURCES, tags);
    for ct in EngineType::ALL {
        assert_eq!(chain_def_for(ct).mod_sources, tags, "{ct:?}");
    }
    // A two-source `ModState` still maps 0 → ENV1 and 1 → LFO1.
    assert_eq!((ModSource::Env1.index(), ModSource::Lfo1.index()), (0, 1));
}

#[test]
fn note_source_is_a_tenth_of_an_octave_law() {
    assert_eq!(note_source(MidiNote::new(60).unwrap()), 0.0);
    assert_eq!(note_source(MidiNote::new(72).unwrap()), 0.1);
    assert_eq!(note_source(MidiNote::new(0).unwrap()), -0.5);
}

/// 24 blocks of `note` with one route `source → CUTOFF` at `amount`.
fn render(source: ModSource, amount: i8, note: u8, vel: u8) -> Vec<f32> {
    let mut p = ParamSnapshot::for_engine(EngineType::Algo);
    p.filter.cutoff = 1000.0;
    let mut ms = ModState::with_sources(8);
    if amount != 0 {
        ms.set_route_addr(source.index(), CUTOFF, amount);
    }
    let mut v = Rig::new(chimera_hal::SAMPLE_RATE);
    v.note_on(
        MidiNote::new(note).unwrap(),
        Velocity::new(vel).unwrap(),
        &p,
    );
    let mut out = Vec::new();
    let mut b = [0.0f32; BLOCK_SIZE];
    for _ in 0..24 {
        v.render(&mut b, &p, &ms);
        out.extend_from_slice(&b);
    }
    out
}

#[test]
fn env1_lfo1_vel_and_note_move_their_destination() {
    for (source, note) in [
        (ModSource::Env1, 60),
        (ModSource::Lfo1, 60),
        (ModSource::Vel, 60),
        (ModSource::Note, 72),
    ] {
        assert_ne!(
            render(source, 100, note, 100),
            render(source, 0, note, 100),
            "{source:?}"
        );
    }
    // VEL follows the velocity. The route's effect is measured against the
    // same velocity with the route at 0, so the engine's own velocity
    // response cancels; a harder note opens the filter further. (ENV 1
    // carries none: `envelope.rs`'s unit test until Task 5, then `note_on`'s
    // signature, which takes none.)
    let effect = |vel| {
        let (on, off) = (
            render(ModSource::Vel, 100, 60, vel),
            render(ModSource::Vel, 0, 60, vel),
        );
        let diff: f32 = on.iter().zip(&off).map(|(a, b)| (a - b).abs()).sum();
        diff / off.iter().map(|x| x.abs()).sum::<f32>()
    };
    assert!(
        effect(120) > effect(30),
        "{} vs {}",
        effect(120),
        effect(30)
    );
}

#[test]
fn the_amount_table_is_the_divide() {
    for a in -127i8..=127 {
        assert_eq!(
            chimera_core::modulation::amount_scale(a).to_bits(),
            (a as f32 / 127.0).to_bits(),
            "{a}"
        );
    }
}

/// Spec § Tests "Matrix": a route from each of the eight voice sources
/// moves its destination (NOTE at note 72, where it isn't 0). WHEEL and
/// PRESSURE rest at 0: `wheel_pressure_test` moves them.
#[test]
fn every_source_moves_cutoff() {
    for s in ModSource::ALL.into_iter().filter(|s| !s.is_perf()) {
        let note = if s == ModSource::Note { 72 } else { 60 };
        assert_ne!(render(s, 127, note, 100), render(s, 0, note, 100), "{s:?}");
    }
}

use chimera_core::modulation::{CUTOFF as CUTOFF_ADDR, FixedCol, MAX_MOD_SOURCES};
use chimera_core::preset::Sound;
use chimera_core::ui::mod_grid::MatrixState;

const DEFAULT_BITS: u16 = 1 << 0 | 1 << 1 | 1 << 7; // ENV1, LFO1, NOTE

#[test]
fn presence_is_apart_from_the_amount() {
    let mut ms = ModState::with_sources(MAX_MOD_SOURCES);
    assert_eq!(ms.routes_into(CUTOFF_ADDR), 0);
    ms.set_fixed(ModSource::Note.index(), FixedCol::Freq, 0);
    assert_eq!(ms.routes_into(CUTOFF_ADDR), 1 << 7, "a route at 0 exists");
    ms.set_route_addr(ModSource::Lfo1.index(), CUTOFF_ADDR, 9);
    assert_eq!(
        ms.routes_into(CUTOFF_ADDR),
        1 << 7 | 1 << 1,
        "set_route_addr creates"
    );
    let values = [1.0f32; MAX_MOD_SOURCES];
    ms.set_fixed(ModSource::Lfo1.index(), FixedCol::Freq, 0);
    assert_eq!(
        ms.fixed_sum(FixedCol::Freq, &values),
        0.0,
        "a present route at 0 adds nothing"
    );
    ms.clear_fixed(ModSource::Note.index(), FixedCol::Freq);
    assert_eq!(ms.routes_into(CUTOFF_ADDR), 1 << 1, "cleared");
}

#[test]
fn presence_survives_sync_from_matrix() {
    let sound = Sound::init(EngineType::Algo);
    let mut m = MatrixState::new();
    m.rebuild_sources(&PART_MOD_SOURCES);
    m.rebuild_dests_from_registry(&sound.dest_registry);
    m.load_amounts(&sound.mod_state);
    assert_eq!(m.fixed_present[FixedCol::Freq.index()], DEFAULT_BITS);
    let mut ms = ModState::new();
    m.sync_into(&mut ms);
    assert_eq!(ms.fixed_present(FixedCol::Freq), DEFAULT_BITS);
}

/// Spec § Tests "Defaults": exactly the three FREQ (CUTOFF) routes at 0,
/// in the fixed column; the registry holds only the wheel's PITCH and
/// LFO 1 DEPTH.
#[test]
fn a_new_sound_has_the_default_routes() {
    for ct in EngineType::ALL {
        let s = Sound::init(ct);
        assert_eq!(s.dest_registry.len(), 2, "{ct:?}");
        assert_eq!(s.mod_state.num_sources(), MAX_MOD_SOURCES);
        assert_eq!(s.mod_state.num_dests(), 2);
        assert_eq!(s.mod_state.routes_into(CUTOFF_ADDR), DEFAULT_BITS, "{ct:?}");
        assert!((0..MAX_MOD_SOURCES).all(|src| s.mod_state.fixed_amount(src, FixedCol::Freq) == 0));
        // TAPE's loop and VA's tone have no end: their INIT routes ENV 1
        // into VCA too.
        let vca = if matches!(ct, EngineType::Tape | EngineType::Va) {
            1 << ModSource::Env1.index()
        } else {
            0
        };
        assert_eq!(s.mod_state.fixed_present(FixedCol::Vca), vca, "{ct:?}");
        if vca != 0 {
            assert_eq!(
                s.mod_state
                    .fixed_amount(ModSource::Env1.index(), FixedCol::Vca),
                127
            );
        }
    }
}

use chimera_core::dsp::modulator::EnvSlot;
use chimera_core::params::EnvParams;

fn env(s: EnvSlot, id: chimera_core::block::ParamId) -> ParamAddr {
    ParamAddr::new(BlockRef::Env(s), id)
}

/// `routes` (source, destination, amount) as a matrix.
fn routed(routes: &[(ModSource, ParamAddr, i8)]) -> ModState {
    let mut ms = ModState::with_sources(MAX_MOD_SOURCES);
    for &(s, a, amt) in routes {
        assert!(ms.set_route_addr(s.index(), a, amt));
    }
    ms
}

/// `blocks` blocks of `v` from now.
fn run(v: &mut Rig, p: &ParamSnapshot, ms: &ModState, blocks: usize) -> Vec<f32> {
    let mut out = Vec::new();
    let mut b = [0.0f32; BLOCK_SIZE];
    for _ in 0..blocks {
        v.render(&mut b, p, ms);
        out.extend_from_slice(&b);
    }
    out
}

/// 24 blocks at note 72 under `routes` (source, destination, amount).
fn render_with(p: &ParamSnapshot, routes: &[(ModSource, ParamAddr, i8)], vel: u8) -> Vec<f32> {
    let mut v = Rig::new(chimera_hal::SAMPLE_RATE);
    v.note_on(MidiNote::new(72).unwrap(), Velocity::new(vel).unwrap(), p);
    run(&mut v, p, &routed(routes), 24)
}

fn plain() -> ParamSnapshot {
    let mut p = ParamSnapshot::for_engine(EngineType::Algo);
    p.filter.cutoff = 1000.0;
    p
}

#[test]
fn env_destinations_are_modulatable() {
    for s in EnvSlot::ALL {
        for id in [
            EnvParams::LEVEL,
            EnvParams::TIME,
            EnvParams::RISE,
            EnvParams::FALL,
            EnvParams::SHAPE,
        ] {
            assert!(env(s, id).modulatable(), "{s:?} {id:?}");
        }
        for id in [
            EnvParams::ATTACK,
            EnvParams::SUSTAIN,
            EnvParams::TYPE,
            EnvParams::HOLD,
        ] {
            assert!(!env(s, id).modulatable(), "{s:?} {id:?}");
        }
    }
}

/// VEL → ENV 1 LEVEL at 100 %: ENV 1's peak is the velocity. A LEVEL
/// route at 0 makes the peak 0, so ENV 1 → CUTOFF then does nothing.
#[test]
fn vel_to_level_scales_env1() {
    let e1_cut = (ModSource::Env1, CUTOFF, 127);
    let level = |amt| (ModSource::Vel, env(EnvSlot::Env1, EnvParams::LEVEL), amt);
    // Against the same velocity without the LEVEL route, so the engine's
    // own velocity response cancels: at full velocity the peak is exactly 1
    // (1.0 × 127/127), a soft note lowers it.
    let no_level = |vel| render_with(&plain(), &[e1_cut], vel);
    assert_eq!(
        render_with(&plain(), &[e1_cut, level(127)], 127),
        no_level(127),
        "full velocity: peak 1"
    );
    assert_ne!(
        render_with(&plain(), &[e1_cut, level(127)], 30),
        no_level(30),
        "a soft note: a lower peak"
    );
    assert_eq!(
        render_with(&plain(), &[e1_cut, level(0)], 100),
        render_with(&plain(), &[(ModSource::Env1, CUTOFF, 0), level(0)], 100)
    );
}

/// TIME acts on A; RISE acts on B and not on A.
#[test]
fn time_and_rise_reach_their_slots() {
    let time = (ModSource::Vel, env(EnvSlot::Env1, EnvParams::TIME), 127);
    let e1 = (ModSource::Env1, CUTOFF, 127);
    assert_ne!(
        render_with(&plain(), &[e1, time], 100),
        render_with(&plain(), &[e1], 100)
    );
    let e3 = (ModSource::Env3, CUTOFF, 127); // ENV 3 is B (ENV, AD)
    let rise3 = (ModSource::Vel, env(EnvSlot::Env3, EnvParams::RISE), 127);
    assert_ne!(
        render_with(&plain(), &[e3, rise3], 100),
        render_with(&plain(), &[e3], 100)
    );
    let rise1 = (ModSource::Vel, env(EnvSlot::Env1, EnvParams::RISE), 127);
    assert_eq!(
        render_with(&plain(), &[e1, rise1], 100),
        render_with(&plain(), &[e1], 100)
    );
}

/// An ENV destination on a slot of the other TYPE does nothing: LEVEL and
/// TIME act on A, RISE, FALL and SHAPE on B.
#[test]
fn env_destinations_are_inert_on_the_other_type() {
    use chimera_core::dsp::modulator::EnvType;
    let e1 = (ModSource::Env1, CUTOFF, 127);
    for (ty, id) in [
        (EnvType::B, EnvParams::LEVEL),
        (EnvType::B, EnvParams::TIME),
        (EnvType::A, EnvParams::FALL),
        (EnvType::A, EnvParams::SHAPE),
    ] {
        let mut p = plain();
        p.envelopes[0].env_type = ty;
        let with = render_with(
            &p,
            &[e1, (ModSource::Vel, env(EnvSlot::Env1, id), 127)],
            100,
        );
        assert_eq!(with, render_with(&p, &[e1], 100), "{ty:?} {id:?}");
    }
}

/// A note on a voice that played before starts as on a fresh voice: its
/// first block's ENV destinations come from its own VEL, not the last note's.
fn reused_voice_starts_fresh(stale_vel: u8, vel: u8) {
    let p = plain();
    let ms = routed(&[
        (ModSource::Vel, env(EnvSlot::Env1, EnvParams::TIME), 127),
        (ModSource::Env1, CUTOFF, 127),
    ]);
    let note = MidiNote::new(72).unwrap();
    let mut v = Rig::new(chimera_hal::SAMPLE_RATE);
    v.note_on(note, Velocity::new(stale_vel).unwrap(), &p);
    run(&mut v, &p, &ms, 24);
    v.note_off();
    for _ in 0..20_000 {
        if !v.is_active() {
            break;
        }
        run(&mut v, &p, &ms, 1);
    }
    assert!(!v.is_active(), "the stale note ends");
    v.note_on(note, Velocity::new(vel).unwrap(), &p);
    let mut fresh = Rig::new(chimera_hal::SAMPLE_RATE);
    fresh.note_on(note, Velocity::new(vel).unwrap(), &p);
    let (got, want) = (run(&mut v, &p, &ms, 8), run(&mut fresh, &p, &ms, 8));
    // The stale note's drive, filter and folder tail, below the engine's
    // idle threshold, stays in the output (about 3e-5 here); a stale ENV
    // destination is ~1e-1 off.
    let diff = got
        .iter()
        .zip(&want)
        .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(diff < 1e-4, "max diff {diff}");
}

#[test]
fn a_soft_note_after_a_hard_one_starts_fresh() {
    reused_voice_starts_fresh(127, 10);
}

#[test]
fn a_hard_note_after_a_soft_one_starts_fresh() {
    reused_voice_starts_fresh(10, 127);
}

/// private #498: VEL → ENV 2 LEVEL scales ENV 2's route into VA AMOUNT; it never
/// stops it. At full velocity the LEVEL route changes nothing.
#[test]
fn a_level_route_on_env2_keeps_env2_moving_va_amount() {
    use chimera_core::dsp::va::VaParams;
    let mut p = ParamSnapshot::for_engine(EngineType::Va);
    // Two unlike oscillators, so the blend is heard.
    (
        p.va_mut().expect("a VA Sound").wave,
        p.va_mut().expect("a VA Sound").coarse,
    ) = ([0.0, 1.0], [0, 7]);
    let amount = ParamAddr::new(BlockRef::Va, VaParams::AMOUNT);
    let e2 = |amt| (ModSource::Env2, amount, amt);
    let level = (ModSource::Vel, env(EnvSlot::Env2, EnvParams::LEVEL), 127);
    assert_ne!(
        render_with(&p, &[e2(127)], 100),
        render_with(&p, &[e2(0)], 100),
        "ENV 2 moves AMOUNT"
    );
    assert_eq!(
        render_with(&p, &[e2(127), level], 127),
        render_with(&p, &[e2(127)], 127),
        "full velocity: peak 1"
    );
    assert_ne!(
        render_with(&p, &[e2(127), level], 100),
        render_with(&p, &[e2(0), level], 100),
        "with the LEVEL route, ENV 2 still moves AMOUNT"
    );
    // BIT BLOOM's: BITS from AMOUNT 0, ENV 2 a SLOW decay to 0.
    use chimera_core::dsp::modulator::EnvSpeed;
    use chimera_core::dsp::va::VaMode;
    let mut b = ParamSnapshot::for_engine(EngineType::Va);
    (
        b.va_mut().expect("a VA Sound").mode,
        b.va_mut().expect("a VA Sound").amount,
        b.va_mut().expect("a VA Sound").wave,
        b.va_mut().expect("a VA Sound").fine,
    ) = (VaMode::Bits, 0.0, [0.0; 2], [0.0, 3.0]);
    let e = &mut b.envelopes[1];
    (e.attack, e.decay, e.sustain, e.speed) = (0.0, 0.5, 0.0, EnvSpeed::Slow);
    let diff = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(a, b)| (a - b).abs()).sum::<f32>();
    let plain = render_with(&b, &[e2(0), level], 100);
    let moved = diff(
        &render_with(&b, &[e2(127)], 100),
        &render_with(&b, &[e2(0)], 100),
    );
    let scaled = diff(&render_with(&b, &[e2(127), level], 100), &plain);
    assert!(
        scaled > 0.3 * moved,
        "BIT BLOOM: ENV 2's move {moved}, under the LEVEL route {scaled}"
    );
}
