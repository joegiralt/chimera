// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The 2040, LADDER, SOFT and tapped FOLD bill what the unit reads.
#[test]
fn the_2040_and_ladder_bill_the_unit() {
    // Unit bench 2026-10-19, rev V, ROUTING, `/VOICE` slope (private #642).
    assert_eq!(FilterKind::K2040.cost(K2040Voice::Exp), Cost(136));
    assert_eq!(FilterKind::K2040.cost(K2040Voice::Rev2), Cost(78));
    assert_eq!(FilterKind::Ladder.cost(K2040Voice::Exp), Cost(176));
    assert_eq!(LADDER_COST, Cost(176));
    // Unit bench 2026-10-22: SOFT 84, SOFT LO 96 over 1 OP; 2026-10-26
    // (ADR 0218): 78 and 90.
    assert_eq!(FxType::Soft.cost(), Cost(90));
    assert_eq!(FxType::Soft.ramp_cost(), Cost(26));
    assert_eq!(chimera_core::taps::TAP_FOLD_COST, Cost(51));
}

/// Every built (TYPE, MODE, VOICE) bills `max(0, cycles − OLD_LP24)`:
/// CLEAN 35–80 and DIRTY 70 sit under LP24's 95 (host counts, plan §
/// Measured, Task 15); the 2040 REV2 78, EXP 136 and LADDER 176 as the
/// unit reads them (private #642, ADR 0104), billed its costliest mode.
#[test]
fn filter_bills_each_type_and_mode() {
    use FilterKind as K;
    let mut seen = 0;
    for k in FilterKind::BUILT {
        for &m in k.modes() {
            for v in K2040Voice::ALL {
                let want = match (k, v) {
                    (K::Svf | K::Dirty, _) => 0,
                    (K::K2040, K2040Voice::Rev2) => 78,
                    (K::K2040, K2040Voice::Exp) => 136,
                    (K::Ladder, _) => LADDER_COST.0,
                    (K::Sem, _) => SEM_COST.0,
                };
                assert_eq!(k.cost(v), Cost(want), "{k:?} {m:?} {v:?}");
                let mut p = chimera_core::params::FilterParams::default();
                p.set_kind(k);
                assert!(p.set_mode(m));
                p.voice = v;
                assert_eq!(p.filter_cost(), Cost(want), "{k:?} {m:?} {v:?}");
                seen += 1;
            }
        }
    }
    assert_eq!(
        seen,
        (8 + 1 + 4 + 5 + 2) * 2,
        "every built pair, each VOICE"
    );
    // Over OLD_LP24 (95): the 2040's and LADDER's steady counts with the
    // block (LADDER's one loop for every mode and its input scan, 210).
    assert!(K::Ladder.cost(K2040Voice::Rev2) >= Cost(210 - 95));
    assert!(K::K2040.cost(K2040Voice::Rev2) >= Cost(110 - 95));
    assert!(K::K2040.cost(K2040Voice::Exp) >= Cost(135 - 95));
}

/// The moving path bills once a block moves, however many things move it:
/// a CUTOFF or RES route, a FREQ or a Q tap. Each figure is the moving
/// loop with its block (and `ramps`' fill) less the steady one, counted:
/// CLEAN LP4 150 − 75, the 2040 REV2 170 − 110 (EXP 190 − 135), DIRTY's
/// one loop 0; `TapShape::apply` 48.45 instructions, 80. At INIT's 20 kHz
/// an LFO on CUTOFF sweeps CLEAN LP4's open top: its loop bills once, for
/// the sweep and the taps alike (ADR 0371).
#[test]
fn the_moving_path_bills_once() {
    use chimera_core::dsp::filter::{CLEAN_MOVE_COST, K2040_MOVE_COST};
    use chimera_core::taps::TAP_SHAPE_COST;
    assert!(CLEAN_MOVE_COST >= Cost(150 - 75));
    assert!(K2040_MOVE_COST >= Cost(170 - 110) && K2040_MOVE_COST >= Cost(200 - 135));
    assert!(LADDER_MOVE_COST >= Cost(280 - 210));
    assert!(TAP_SHAPE_COST >= Cost(80));
    let none = ModState::new();
    for (k, mv) in [
        (FilterKind::Svf, CLEAN_MOVE_COST),
        (FilterKind::K2040, K2040_MOVE_COST),
        (FilterKind::Dirty, Cost::ZERO),
        (FilterKind::Ladder, LADDER_MOVE_COST),
        (FilterKind::Sem, SEM_MOVE_COST),
    ] {
        assert_eq!(k.move_cost(), mv, "{k:?}");
        let mut p = on(k);
        let steady = Voice::filter_cost(&p, &none);
        assert_eq!(steady, p.filter.filter_cost(), "{k:?}");
        assert_eq!(Voice::filter_cost(&p, &cutoff_lfo(0)), steady, "{k:?} 0");
        assert_eq!(
            Voice::filter_cost(&p, &cutoff_lfo(64)),
            steady + mv + k.open_cost(),
            "{k:?}"
        );
        let mut res = ModState::with_sources(8);
        res.set_fixed(ModSource::Lfo2.index(), FixedCol::Q, -3);
        assert_eq!(Voice::filter_cost(&p, &res), steady + mv, "{k:?} RES");
        // Taps: the move once, `apply` once, however many taps.
        p.taps.set(TapOp::Op5, FixedCol::Freq, 40);
        assert_eq!(
            Voice::filter_cost(&p, &none),
            steady + mv + TAP_SHAPE_COST + k.open_cost(),
            "{k:?}"
        );
        p.taps.set(TapOp::Op6, FixedCol::Q, -9);
        p.taps.set(TapOp::Op5, FixedCol::Q, 9);
        assert_eq!(
            Voice::filter_cost(&p, &cutoff_lfo(64)),
            steady + mv + TAP_SHAPE_COST + k.open_cost(),
            "{k:?} not twice"
        );
        // Off ALGO the taps are inert.
        let mut m = ParamSnapshot::for_engine(EngineType::Modal);
        (m.filter, m.taps) = (p.filter, p.taps);
        assert_eq!(Voice::filter_cost(&m, &none), steady, "{k:?} MODAL");
    }
}

/// Each tap destination bills its loop: the tap-VCA 15.25 instructions
/// with its block, 30; the FOLD's tapped loop 72.5 (125 with its block)
/// over the folder's moving 45 (80); each wanted op's capture 8.75, 15.
#[test]
fn taps_bill_each_destination() {
    whole_bills();
    use chimera_core::taps::{TAP_CAPTURE_COST, TAP_FOLD_COST, TAP_VCA_COST};
    assert!(TAP_VCA_COST >= Cost(30) && TAP_FOLD_COST >= Cost(51));
    assert!(TAP_CAPTURE_COST >= Cost(15) && FxType::Fold.ramp_cost() >= Cost(80 - 45));
    let none = ModState::new();
    let base = ParamSnapshot::for_engine(EngineType::Algo);
    let bare = Voice::cost(&base, &none);
    assert_eq!(
        bare,
        EngineSlot::cost(&base, &none) + Voice::CHAIN_COST + LP24 + ModRouting::BASE,
        "no taps: as before"
    );
    let with = |taps: &[(TapOp, FixedCol, i8)], fold: f32| {
        let mut p = base.clone();
        p.fx.set_type(FxType::Fold);
        p.fx.pots[0] = fold;
        for &(op, c, a) in taps {
            p.taps.set(op, c, a);
        }
        p
    };
    let (op5, op6) = (TapOp::Op5, TapOp::Op6);
    let one = with(&[(op5, FixedCol::Vca, 64)], 0.0);
    assert_eq!(
        Voice::cost(&one, &none),
        bare + TAP_VCA_COST + TAP_CAPTURE_COST
    );
    let two = with(&[(op5, FixedCol::Vca, 64), (op6, FixedCol::Vca, -1)], 0.0);
    assert_eq!(
        Voice::cost(&two, &none),
        bare + TAP_VCA_COST + TAP_CAPTURE_COST + TAP_CAPTURE_COST,
        "one tap-VCA loop, two captures"
    );
    let zero = with(&[(op5, FixedCol::Vca, 0)], 0.0);
    assert_eq!(Voice::cost(&zero, &none), bare, "a 0 tap bills nothing");
    let fold = with(&[(op6, FixedCol::Fx, 64)], 0.0);
    assert_eq!(
        Voice::cost(&fold, &none),
        bare + FxType::Fold.cost() + FxType::Fold.ramp_cost() + TAP_FOLD_COST + TAP_CAPTURE_COST
    );
    let stored = with(&[], 0.5);
    let fold = with(&[(op6, FixedCol::Fx, 64)], 0.5);
    assert_eq!(
        Voice::cost(&fold, &none),
        Voice::cost(&stored, &none) + FxType::Fold.ramp_cost() + TAP_FOLD_COST + TAP_CAPTURE_COST
    );
    // An FX route already ramps the fold: the tap adds its loop only.
    let mut ms = ModState::with_sources(8);
    ms.set_fixed(ModSource::Lfo1.index(), FixedCol::Fx, 20);
    assert_eq!(
        Voice::cost(&fold, &ms),
        Voice::cost(&stored, &ms) + TAP_FOLD_COST + TAP_CAPTURE_COST
    );
    // Every destination off ALGO: nothing.
    let all = with(
        &[
            (op5, FixedCol::Vca, 64),
            (op6, FixedCol::Fx, 64),
            (op5, FixedCol::Freq, 64),
            (op6, FixedCol::Q, 64),
        ],
        0.0,
    );
    let mut modal = ParamSnapshot::for_engine(EngineType::Modal);
    let plain = Voice::cost(&modal, &none);
    modal.taps = all.taps;
    assert_eq!(Voice::cost(&modal, &none), plain, "MODAL");
}

/// LEVEL's clipper bills while it can run: stored over ½, or routed, on
/// CLEAN and DIRTY (the 2040 has none). The fading loop, 20 instructions
/// a sample, is the bill: 35.
#[test]
fn level_bills_while_it_can_clip() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::filter::FILTER_LEVEL_COST;
    use chimera_core::params::FilterParams;
    assert!(FILTER_LEVEL_COST >= Cost(35));
    let none = ModState::new();
    let mut routed = ModState::from_registry(&chimera_core::mod_path::ModDestRegistry::new(), 8);
    let d = routed
        .push(ParamAddr::new(BlockRef::Filter, FilterParams::LEVEL))
        .unwrap();
    routed.set_route(ModSource::Lfo1.index(), d, 5);
    for (k, lvl) in [
        (FilterKind::Svf, FILTER_LEVEL_COST),
        (FilterKind::Dirty, FILTER_LEVEL_COST),
        (FilterKind::K2040, Cost::ZERO),
        (FilterKind::Ladder, Cost::ZERO),
        (FilterKind::Sem, Cost::ZERO),
    ] {
        assert_eq!(k.level_cost(), lvl, "{k:?}");
        let mut p = on(k);
        let steady = p.filter.filter_cost();
        assert_eq!(Voice::filter_cost(&p, &none), steady, "{k:?} ½");
        assert_eq!(
            Voice::filter_cost(&p, &routed),
            steady + lvl,
            "{k:?} routed"
        );
        p.filter.level = 0.6;
        assert_eq!(Voice::filter_cost(&p, &none), steady + lvl, "{k:?} 0.6");
        p.filter.level = 1.0;
        assert_eq!(Voice::filter_cost(&p, &none), steady + lvl, "{k:?} 1");
    }
}

/// After LEVEL is set back to ½ the clipper runs on while the ease lands
/// and the fade falls: the voice bills it (`held_level_extra`) until it
/// stops, and never twice.
#[test]
fn a_running_clipper_bills_until_it_stops() {
    use chimera_core::dsp::algo::waves::WaveId;
    use chimera_core::dsp::filter::FILTER_LEVEL_COST;
    use chimera_core::{MidiNote, Velocity};
    let mut p = ParamSnapshot::for_engine(EngineType::Algo);
    *p.algo_mut().expect("an ALGO Sound") = AlgoParams::single(WaveId::SAW);
    p.filter.level = 0.75;
    let mods = ModState::new();
    let mut rig = common::rig::Rig::new(chimera_hal::SAMPLE_RATE);
    rig.note_on(MidiNote::new(45).unwrap(), Velocity::new(127).unwrap(), &p);
    let mut buf = [0.0f32; chimera_hal::BLOCK_SIZE];
    rig.render_glided(&mut buf, &p, &mods);
    assert!(rig.voice.filter_level_running());
    assert_eq!(
        rig.voice.held_level_extra(&p, &mods),
        Cost::ZERO,
        "billed already"
    );
    p.filter.level = 0.5;
    let mut billed = 0;
    for _ in 0..400 {
        rig.render_glided(&mut buf, &p, &mods);
        let extra = rig.voice.held_level_extra(&p, &mods);
        assert_eq!(
            extra,
            if rig.voice.filter_level_running() {
                FILTER_LEVEL_COST
            } else {
                Cost::ZERO
            }
        );
        billed += usize::from(extra != Cost::ZERO);
    }
    assert!(billed > 15 && !rig.voice.filter_level_running(), "{billed}");
}

/// The 2040 bills by its VOICE alone (spec § Cost), as measured over
/// `OLD_LP24` (95): REV2 78 cycles, EXP 136 (the unit's, private #642); CLEAN ignores VOICE.
#[test]
fn the_2040_bills_its_voice() {
    whole_bills();
    let mut f = chimera_core::params::FilterParams::default();
    f.set_kind(FilterKind::K2040);
    for (v, want) in [(K2040Voice::Rev2, 78), (K2040Voice::Exp, 136)] {
        f.voice = v;
        assert_eq!(f.filter_cost(), Cost(want), "{v:?}");
    }
    let mut p = ParamSnapshot::default();
    let mods = ModState::new();
    let clean = Voice::cost(&p, &mods);
    p.filter.voice = K2040Voice::Exp;
    assert_eq!(Voice::cost(&p, &mods), clean, "VOICE is inert on CLEAN");
    p.filter.set_kind(FilterKind::K2040);
    assert_eq!(Voice::cost(&p, &mods).0, clean.0 + 136);
    p.filter.voice = K2040Voice::Rev2;
    assert_eq!(Voice::cost(&p, &mods).0, clean.0 + 78);
}

/// DIRTY bills 0 over `OLD_LP24` in every mode, VOICE inert (spec § Cost:
/// it counts under LP24's 95 cycles).
#[test]
fn dirty_bills_nothing_over_lp24() {
    whole_bills();
    let mut p = ParamSnapshot::default();
    let mods = ModState::new();
    let clean = Voice::cost(&p, &mods);
    p.filter.set_kind(FilterKind::Dirty);
    for &m in FilterKind::Dirty.modes() {
        assert!(p.filter.set_mode(m));
        for v in K2040Voice::ALL {
            p.filter.voice = v;
            assert_eq!(p.filter.filter_cost(), Cost(0), "{m:?} {v:?}");
            assert_eq!(Voice::cost(&p, &mods), clean, "{m:?} {v:?}");
        }
    }
}

/// ADR 0371: a CUTOFF route that can sweep CLEAN LP4 into its open top
/// bills the band's loop, `CLEAN_OPEN_COST`. The bench's ENV TOP (1 OP,
/// LP4 at 16 kHz, ENV 2 BURST CYC into CUTOFF at 127) reads 798 on the
/// 0.4.1 unit (rev V at 480 MHz, 10b08f49, 12 voices), billed 596 before.
#[test]
fn a_cutoff_route_into_the_open_top_bills_its_loop() {
    whole_bills();
    use chimera_core::dsp::filter::{CLEAN_OPEN_COST, FB_COST};
    use chimera_core::dsp::modulator::{EnvForm, EnvType, Func};
    use chimera_core::modulation::CUTOFF;
    assert_eq!(CLEAN_OPEN_COST, Cost(225));
    let mut params = ParamSnapshot::for_engine(EngineType::Algo);
    for (idx, op) in params
        .algo_mut()
        .expect("an ALGO Sound")
        .ops
        .iter_mut()
        .enumerate()
    {
        op.level = if idx == 0 { 99 } else { 0 };
    }
    assert!(params.filter.set_mode(FilterMode::Lp24));
    params.filter.cutoff = 16_000.0;
    let env = &mut params.envelopes[1];
    env.env_type = EnvType::B;
    env.func.set_func(Func::Burst(EnvForm::Cycle));
    env.func.shape = 0.8;
    let route = |source: ModSource, amount: i8| {
        let mut mods = ModState::with_sources(MAX_MOD_SOURCES);
        assert!(mods.set_route_addr(source.index(), CUTOFF, amount));
        mods
    };
    let env_top = route(ModSource::Env2, 127);
    let bill = Voice::cost(&params, &env_top);
    assert!(bill >= Cost(798), "ENV TOP: {bill:?}");
    let swept = Voice::filter_cost(&params, &env_top);
    let unswept = Cost(swept.0 - CLEAN_OPEN_COST.0);
    // LP2 has no open top.
    let mut lp2 = params.clone();
    assert!(lp2.filter.set_mode(FilterMode::Lp12));
    assert_eq!(Voice::filter_cost(&lp2, &env_top), unswept, "LP2");
    // VEL at 10 from 1 kHz reaches 1.7 kHz: under the band.
    let mut low = params.clone();
    low.filter.cutoff = 1_000.0;
    assert_eq!(
        Voice::filter_cost(&low, &route(ModSource::Vel, 10)),
        unswept,
        "short"
    );
    // At the top, ENV A pushing up holds it there; an LFO sweeps it down.
    let mut top = params.clone();
    top.filter.cutoff = 20_000.0;
    top.envelopes[1].env_type = EnvType::A;
    assert_eq!(
        Voice::filter_cost(&top, &route(ModSource::Env2, 40)),
        unswept,
        "pinned"
    );
    assert_eq!(
        Voice::filter_cost(&top, &route(ModSource::Env2, -40)),
        swept
    );
    assert_eq!(Voice::filter_cost(&top, &route(ModSource::Lfo1, 40)), swept);
    // Under FB too the loop bills once.
    let mut fed = params.clone();
    fed.filter.fb = 0.5;
    assert_eq!(Voice::filter_cost(&fed, &env_top), swept + FB_COST);
}
