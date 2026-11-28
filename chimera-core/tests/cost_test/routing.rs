// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The spec's shape, billed high: the defaults `BASE`; ENV 2 (A) on the
/// VCA `BASE + CLAMP + ENV_A`; the worst case, three BURST B slots (the
/// costliest B mode) and the seven other sources (WHEEL and PRESSURE
/// among them, private #514), `BASE + CLAMP + 3·(ENV_B + BURST) + 7·OTHER`.
#[test]
fn mod_routing_bills_the_spec_shape() {
    use ModRouting as M;
    use chimera_core::dsp::modulator::{EnvType, FuncMode};
    let p = ParamSnapshot::for_engine(EngineType::Algo);
    let defaults =
        chimera_core::preset::Sound::plain_init(chimera_core::params::EngineType::Algo).mod_state;
    assert_eq!(M::cost(&p, &defaults), M::BASE);
    assert_eq!(
        M::cost(&p, &routed(&[ModSource::Env2])),
        M::BASE + M::CLAMP + M::ENV_A
    );
    let mut worst = p.clone();
    for e in worst.envelopes.iter_mut() {
        (e.env_type, e.func.mode) = (EnvType::B, FuncMode::Burst);
    }
    let three_b = M::ENV_B + M::BURST + M::ENV_B + M::BURST + M::ENV_B + M::BURST;
    let eight_other = Cost(8 * M::OTHER.0);
    assert_eq!(
        M::cost(&worst, &routed(&ModSource::ALL)),
        M::BASE + M::CLAMP + three_b + eight_other
    );
    // A route into ENV 2's SHAPE bills the curve on a centred B ENV, SLIDE
    // for the coefficient rebuild the same route causes, and its sum.
    let mut b2 = p.clone();
    (b2.envelopes[1].env_type, b2.envelopes[1].func.mode) = (EnvType::B, FuncMode::Env);
    let mut shaped = routed(&[ModSource::Env2]);
    let d = shaped
        .push(chimera_core::addr::ParamAddr::new(
            chimera_core::addr::BlockRef::Env(chimera_core::dsp::modulator::EnvSlot::Env2),
            chimera_core::params::EnvParams::SHAPE,
        ))
        .unwrap();
    shaped.set_route(ModSource::Lfo1.index(), d, 64);
    assert_eq!(
        M::cost(&b2, &routed(&[ModSource::Env2])),
        M::BASE + M::CLAMP + M::ENV_B
    );
    assert_eq!(
        M::cost(&b2, &shaped),
        M::BASE + M::CLAMP + M::ENV_B + M::CURVE + M::SLIDE + M::DEST_FIRST
    );
    // Measured 2026-09-28 (Task 13): 47, 47 + 24 + 28, and
    // 47 + 24 + 3·(98 + 76) + 7·8; SLIDE's row (ADR 0252) one more 8, as
    // WHEEL's and PRESSURE's.
    assert_eq!(
        (M::BASE, M::cost(&p, &routed(&[ModSource::Env2]))),
        (Cost(47), Cost(99))
    );
    // 657 until the 883b worst blocks raised ENV_B, SLIDE and the
    // destinations (ADR 0262).
    assert_eq!(M::cost(&worst, &routed(&ModSource::ALL)), Cost(723));
}

/// Each destination other than the VCA with a route of nonzero amount
/// bills `DEST_FIRST`, then `DEST` each; the default routes, at 0, bill
/// nothing. An ENV slot's LEVEL counts (its sum runs), and bills `LEVEL`
/// on top only while that slot feeds the VCA.
#[test]
fn mod_routing_bills_each_routed_destination() {
    use ModRouting as M;
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::modulator::EnvSlot;
    use chimera_core::params::EnvParams;
    let p = ParamSnapshot::for_engine(EngineType::Algo);
    let fold = FixedCol::Fx.addr();
    let level = |s| ParamAddr::new(BlockRef::Env(s), EnvParams::LEVEL);
    let mut ms = chimera_core::preset::Sound::plain_init(EngineType::Algo).mod_state;
    ms.set_route_addr(ModSource::Lfo3.index(), fold, 0);
    assert_eq!(M::cost(&p, &ms), M::BASE, "amount 0");
    let l = ms.push(level(EnvSlot::Env1)).unwrap();
    ms.set_route(ModSource::Vel.index(), l, 64);
    assert_eq!(
        M::cost(&p, &ms),
        M::BASE + M::DEST_FIRST,
        "LEVEL off the VCA"
    );
    ms.set_route_addr(ModSource::Lfo3.index(), fold, 64);
    assert_eq!(M::cost(&p, &ms), M::BASE + M::DEST_FIRST + M::DEST);
    let cutoff = chimera_core::modulation::CUTOFF;
    ms.set_route_addr(ModSource::Env1.index(), cutoff, 32);
    ms.set_route_addr(ModSource::Note.index(), cutoff, 32);
    assert_eq!(
        M::cost(&p, &ms),
        M::BASE + M::DEST_FIRST + M::DEST + M::DEST,
        "one per column"
    );

    // ENV 2 (A) on the VCA, LFO 1 into its LEVEL: the peak ramps.
    let mut vca = routed(&[ModSource::Env2]);
    let d = vca.push(level(EnvSlot::Env2)).unwrap();
    vca.set_route(ModSource::Lfo1.index(), d, 127);
    assert_eq!(
        M::cost(&p, &vca),
        M::BASE + M::CLAMP + M::ENV_A + M::LEVEL + M::DEST_FIRST
    );
}

/// Each LFO slot of type FUNC bills `FUNC`, routed or not: every slot runs
/// every block.
#[test]
fn mod_routing_bills_each_func_lfo() {
    use ModRouting as M;
    use chimera_core::dsp::modulator::LfoType;
    let mut p = ParamSnapshot::for_engine(EngineType::Algo);
    let none = ModState::new();
    assert_eq!(M::cost(&p, &none), M::BASE);
    p.lfos[0].lfo_type = LfoType::Func;
    p.lfos[2].lfo_type = LfoType::Func;
    assert_eq!(M::cost(&p, &none), M::BASE + M::FUNC + M::FUNC);
}

/// The slot bills its type once P1 runs it (0.001 or more, as `runs`
/// tests it) or a route of nonzero amount on P1 may; a route on any pot or
/// MIX adds the type's ramp. OFF bills nothing, whatever its pots.
#[test]
fn voice_bills_the_fx_type_when_it_can_run() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    let base = ParamSnapshot::for_engine(EngineType::Algo);
    let none = ModState::new();
    let bare = Voice::cost(&base, &none);
    let mut off = base.clone();
    off.fx.pots[0] = 1.0;
    assert_eq!(Voice::cost(&off, &none), bare, "OFF");
    let mut soft = base.clone();
    soft.fx.set_type(FxType::Soft);
    soft.fx.pots[0] = 0.000_9;
    assert_eq!(Voice::cost(&soft, &none), bare, "below the threshold");
    soft.fx.pots[0] = 0.001;
    assert_eq!(Voice::cost(&soft, &none), bare + FxType::Soft.cost());
    let mut fold = soft.clone();
    fold.fx.set_type(FxType::Fold);
    assert_eq!(Voice::cost(&fold, &none), bare + FxType::Fold.cost());
    // Stored at 0, a route on P1: 0 bills nothing, anything else the type
    // and its ramp.
    let p1 = ParamAddr::new(BlockRef::VoiceFx, VoiceFxParams::P1);
    let mut at0 = fold.clone();
    at0.fx.pots[0] = 0.0;
    let empty = chimera_core::mod_path::ModDestRegistry::new();
    let mut ms = ModState::from_registry(&empty, 8);
    ms.set_route_addr(ModSource::Vel.index(), p1, 0);
    assert_eq!(Voice::cost(&at0, &ms), bare);
    ms.set_route_addr(ModSource::Vel.index(), p1, -1);
    assert_eq!(
        Voice::cost(&at0, &ms),
        bare + FxType::Fold.cost() + FxType::Fold.ramp_cost() + ModRouting::DEST_FIRST
    );
    // A route on P2 alone ramps a type its stored P1 runs (I1).
    let mut ms = ModState::from_registry(&empty, 8);
    let t = ms
        .push(ParamAddr::new(BlockRef::VoiceFx, VoiceFxParams::P2))
        .unwrap();
    ms.set_route(ModSource::Vel.index(), t, 1);
    soft.fx.pots[0] = 0.3;
    assert_eq!(
        Voice::cost(&soft, &ms),
        bare + FxType::Soft.cost() + FxType::Soft.ramp_cost() + ModRouting::DEST_FIRST
    );
    assert_eq!(Voice::cost(&base, &ms), bare + ModRouting::DEST_FIRST);
}

/// An FX tap acts only under FOLD: under SOFT or OFF it bills nothing, not
/// even its op's capture.
#[test]
fn fx_taps_are_inert_off_fold() {
    let none = ModState::new();
    for ty in [FxType::Off, FxType::Soft] {
        let mut p = ParamSnapshot::for_engine(EngineType::Algo);
        p.fx.set_type(ty);
        p.fx.pots[0] = 0.5;
        let plain = Voice::cost(&p, &none);
        p.taps.set(TapOp::Op6, FixedCol::Fx, 64);
        assert_eq!(Voice::cost(&p, &none), plain, "{ty:?}");
    }
}

/// BURST mode adds `BURST` on top of `ENV_B`; B in ENV or LFO
/// mode does not.
#[test]
fn mod_routing_bills_burst_only_in_burst_mode() {
    use ModRouting as M;
    use chimera_core::dsp::modulator::{EnvType, FuncMode};
    let mut p = ParamSnapshot::for_engine(EngineType::Algo);
    p.envelopes[1].env_type = EnvType::B;
    let mods = routed(&[ModSource::Env2]);

    p.envelopes[1].func.mode = FuncMode::Burst;
    assert_eq!(M::cost(&p, &mods), M::BASE + M::CLAMP + M::ENV_B + M::BURST);

    p.envelopes[1].func.mode = FuncMode::Env;
    assert_eq!(M::cost(&p, &mods), M::BASE + M::CLAMP + M::ENV_B);

    p.envelopes[1].func.mode = FuncMode::Lfo;
    assert_eq!(M::cost(&p, &mods), M::BASE + M::CLAMP + M::ENV_B);
}

/// A route into an ENV slot's TIME, RISE, FALL or SHAPE bills `SLIDE`, once
/// per slot, whether or not that slot feeds the VCA.
#[test]
fn mod_routing_bills_slide_for_a_rebuilt_slot() {
    use ModRouting as M;
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::modulator::EnvSlot;
    use chimera_core::params::EnvParams;
    let p = ParamSnapshot::for_engine(EngineType::Algo);

    // No VCA route at all: SLIDE still bills on top of BASE alone.
    let mut reg = chimera_core::mod_path::ModDestRegistry::new();
    reg.add(
        ParamAddr::new(BlockRef::Env(EnvSlot::Env1), EnvParams::RISE),
        *b"E1 RISE\0",
    )
    .unwrap();
    let mut mods = ModState::from_registry(&reg, 8);
    assert_eq!(M::cost(&p, &mods), M::BASE, "no route yet");
    mods.set_route(ModSource::Lfo1.index(), 0, 64);
    assert_eq!(M::cost(&p, &mods), M::BASE + M::SLIDE + M::DEST_FIRST);

    // Each of TIME, FALL and SHAPE bills it too, one SLIDE per slot even
    // with more than one of the four routed.
    let mut reg = chimera_core::mod_path::ModDestRegistry::new();
    for (addr, label) in [
        (
            ParamAddr::new(BlockRef::Env(EnvSlot::Env3), EnvParams::TIME),
            *b"E3 TIME\0",
        ),
        (
            ParamAddr::new(BlockRef::Env(EnvSlot::Env3), EnvParams::FALL),
            *b"E3 FALL\0",
        ),
        (
            ParamAddr::new(BlockRef::Env(EnvSlot::Env3), EnvParams::SHAPE),
            *b"E3SHAPE\0",
        ),
    ] {
        reg.add(addr, label).unwrap();
    }
    let mut mods = ModState::from_registry(&reg, 8);
    for d in 0..3 {
        mods.set_route(ModSource::Lfo1.index(), d, 64);
    }
    assert_eq!(
        M::cost(&p, &mods),
        M::BASE + M::SLIDE + M::DEST_FIRST + M::DEST + M::DEST,
        "one SLIDE, not three"
    );

    // On top of a VCA term, SLIDE still adds.
    let mut with_vca = routed(&[ModSource::Env2]);
    let d = with_vca
        .push(ParamAddr::new(
            BlockRef::Env(EnvSlot::Env2),
            EnvParams::RISE,
        ))
        .unwrap();
    with_vca.set_route(ModSource::Lfo1.index(), d, 64);
    assert_eq!(
        M::cost(&p, &with_vca),
        M::BASE + M::CLAMP + M::ENV_A + M::SLIDE + M::DEST_FIRST
    );
}
