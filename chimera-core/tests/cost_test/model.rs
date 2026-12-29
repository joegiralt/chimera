// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// What the 7,500-cycle budget allows with the FX bus (the whole bus at
/// its worst) running: as many voices of each engine's default Sound as
/// fit, up to `MAX_VOICES`.
#[test]
fn budget_capacity_per_engine() {
    let budget = SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost();
    let fits = |e: EngineType, n: u32| FxBus::COST.0 + n * voice_cost(e).0 <= budget.0;
    for e in EngineType::ALL {
        let k = ((budget.0 - FxBus::COST.0) / voice_cost(e).0).min(MAX_VOICES as u32);
        assert!(fits(e, k), "{e:?} should fit {k}");
        if k < MAX_VOICES as u32 {
            assert!(!fits(e, k + 1), "{e:?} should not fit {}", k + 1);
        }
    }
}

/// A14 ∪ A22 is eight links; the 0.4 unit's WC reads 988 (ADR 0343).
#[test]
fn the_worst_case_is_the_sum_of_its_terms() {
    let sum = AlgoEngine::COST_BASE.0
        + 6 * AlgoEngine::COST_OP.0
        + 8 * AlgoEngine::COST_LINK.0
        + 6 * AlgoEngine::COST_FEEDBACK.0;
    assert_eq!(cost(&worst()), sum);
    assert_eq!(
        Voice::CHAIN_COST.0 + sum,
        956,
        "WC reads 988 with the pool and CLEAN"
    );
}

/// Each bench row's `/VOICE` reading, 2026-09-27, is billed at or above.
#[test]
fn the_model_bills_every_bench_row_high() {
    let row = |alg: AlgoId, lit: &[usize], fb: u8| {
        let mut p = AlgoParams::default();
        p.try_set_algs(alg, alg).unwrap();
        for (i, op) in p.ops.iter_mut().enumerate() {
            (op.level, op.feedback) = (
                if lit.contains(&i) { 99 } else { 0 },
                chimera_core::dsp::algo::params::Fdbk::tx(fb),
            );
        }
        Voice::CHAIN_COST.0 + cost(&p)
    };
    let all = [0, 1, 2, 3, 4, 5];
    for (name, billed, measured) in [
        ("1 OP", row(AlgoId::A1, &[0], 0), 436),
        ("ALT", row(AlgoId::A1, &[0, 2, 4], 0), 556),
        ("6 OP", row(AlgoId::A1, &all, 0), 720),
        ("CHAIN", row(AlgoId::A17, &all, 0), 776),
        ("CHN FB", row(AlgoId::A17, &all, 7), 777),
        ("WC", Voice::CHAIN_COST.0 + cost(&worst()), 790),
        ("A16+17", Voice::CHAIN_COST.0 + cost(&a16_a17()), 821),
    ] {
        assert!(billed >= measured, "{name}: {billed} < {measured}");
    }
    // The TAPE rows (spec § 5), TAPE and AGE at 0.5 on each, as the bench
    // plays them; read cold on the unit (TAPE COLD, 2026-10-22, private #771; its
    // LOOP row found the arena full under the booted project).
    // WALK's DIRECTIONs and TRON are the old LOOP, PING-PONG, ONESHOT and
    // TRON (ADR 0203).
    let (lp, ping, one) = (Way::Loop, Way::Ping, Way::One);
    let tape = |w: Way, (start, end): (f32, f32), steal_glide: bool| {
        let mut p = tape_sound(w.machine().model());
        p.tape_mut().expect("a TAPE Sound").set_way(w);
        let settings = p.tape_mut().expect("a TAPE Sound");
        (settings.tape, settings.age, settings.start, settings.end) = (0.5, 0.5, start, end);
        if steal_glide {
            p.pitch.steal = chimera_core::params::Steal::Glide;
        }
        Voice::CHAIN_COST.0 + EngineSlot::cost(&p, &ModState::new()).0
    };
    let (fwd, rev) = ((0.0, 1.0), (1.0, 0.0));
    for (name, billed, measured) in [
        ("TAPE LOOP", tape(lp, fwd, false), 0),
        ("TAPE STRETCH", tape(Way::Stretch, fwd, false), 613),
        // ±12 st every block: billed as a glide or a deep route is.
        ("TAPE WAVE C7", tape(Way::Wave, fwd, true), 535),
        ("TAPE WAVE", tape(Way::Wave, fwd, false), 530),
        // LOOP's, TRON's and PING-PONG's rows bill their loop's band over
        // these (ADR 0211): tape_loop_bill_test holds each reading.
        ("TINY SCRUB 8", tape(Way::Scrub, fwd, false), 555),
        ("TINY SCRUB", tape(Way::Scrub, fwd, false), 501),
        ("TINY 1SHOT", tape(one, fwd, false), 418),
    ] {
        assert!(billed >= measured, "{name}: {billed} < {measured}");
    }
    assert_eq!(tape(lp, fwd, false), 36 + 520 + 40);
    let _ = (rev, ping);
    assert_eq!(tape(Way::Stretch, fwd, false), 36 + 540 + 40);
    assert_eq!(tape(Way::Wave, fwd, true), 36 + 825 + 40);
    assert_eq!(tape(one, fwd, false), 36 + 345 + 40);
    assert_eq!(tape(Way::Tron, fwd, false), 36 + 520 + 40);
    // STRETCH GRAIN, with the source's PERIOD and with its own: 1,020 and
    // 1,019 cold.
    let mut grain = tape_sound(chimera_core::dsp::tape_engine::TapeModel::Stretch);
    grain.tape_mut().expect("a TAPE Sound").machine = TapeMachine::Stretch;
    grain.tape_mut().expect("a TAPE Sound").kind =
        chimera_core::dsp::tape_engine::StretchType::Grain;
    let settings = grain.tape_mut().expect("a TAPE Sound");
    (settings.tape, settings.age) = (0.5, 0.5);
    let billed = Voice::CHAIN_COST.0 + EngineSlot::cost(&grain, &ModState::new()).0;
    assert!(billed >= 1_020, "GRAIN: {billed}");
}

/// The Task 13 bench (rev V, 480 MHz, 2026-09-28, the bench-t13c run):
/// each ROUTING row billed at or above its reading. Every row is 1 OP (A1)
/// but A16+17. SVF HOT, LP24 HOT and Task 18's filter rows (SVF, CLEAN MOVE,
/// 2040, DIRTY, TAP FREQ, TAP VCA) are bench-only until read. The rows mirror
/// `ROUTING`'s builders in chimera-stm32/src/bench/routing.rs (`on_vca`,
/// `b_on_vca`, `slide`, `mods`, `one_op`, `one_dest`, `a_level`): change
/// one, change the other.
#[test]
fn the_model_bills_every_routing_row_high() {
    whole_bills();
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::modulator::{EnvForm, EnvSlot, EnvType, Func, LfoForm, LfoType};
    use chimera_core::params::EnvParams;
    let one = || {
        let mut p = ParamSnapshot::for_engine(EngineType::Algo);
        for (i, op) in p
            .algo_mut()
            .expect("an ALGO Sound")
            .ops
            .iter_mut()
            .enumerate()
        {
            op.level = if i == 0 { 99 } else { 0 };
        }
        p
    };
    let b = |f: Func, shape: f32| {
        let mut p = one();
        let e2 = &mut p.envelopes[1];
        (e2.env_type, e2.func.shape) = (EnvType::B, shape);
        e2.func.set_func(f);
        p
    };
    let env2 = |q| ParamAddr::new(BlockRef::Env(EnvSlot::Env2), q);
    let slide = || {
        let mut ms = routed(&[ModSource::Env2]);
        for q in [
            EnvParams::TIME,
            EnvParams::RISE,
            EnvParams::FALL,
            EnvParams::SHAPE,
        ] {
            let d = ms.push(env2(q)).unwrap();
            ms.set_route(ModSource::Lfo1.index(), d, 32);
        }
        ms
    };
    let mut a16 = ParamSnapshot::for_engine(EngineType::Algo);
    *a16.algo_mut().expect("an ALGO Sound") = a16_a17();
    let env_b = |f| b(f, 0.8);
    let vca = || routed(&[ModSource::Env2]);
    let dest = |t: LfoType| {
        let mut p = one();
        p.lfos[0].lfo_type = t;
        let mut ms = ModState::from_registry(&chimera_core::mod_path::ModDestRegistry::new(), 8);
        let d = ms
            .push(ParamAddr::new(BlockRef::Algo, AlgoParams::MORPH))
            .unwrap();
        ms.set_route(ModSource::Lfo1.index(), d, 127);
        (p, ms)
    };
    let a_level = {
        let mut ms = vca();
        let d = ms.push(env2(EnvParams::LEVEL)).unwrap();
        ms.set_route(ModSource::Lfo1.index(), d, 127);
        ms
    };
    let (mut fold, mut drive) = (one(), one());
    fold.fx.set_type(FxType::Fold);
    drive.fx.set_type(FxType::Soft);
    (fold.fx.pots[0], drive.fx.pots[0]) = (1.0, 1.0);
    let (d1, fl) = (dest(LfoType::Classic), dest(LfoType::Func));
    let mut svf = one();
    svf.filter.set_mode(FilterMode::Phaser);
    for (name, p, ms, measured) in [
        ("1 OP", one(), ModState::new(), 483),
        // BENCH screen, the 13b run.
        ("A16+17", a16, ModState::new(), 861),
        ("MODS", mods_row().0, mods_row().1, 668),
        // The old SVF's PHASER read 500 and went with it; NOTCH2 counts
        // 35 cycles to LP24's 95 (Task 15), so the row is 1 OP's until
        // the bench's NOTCH2 row is read.
        ("NOTCH2", svf, ModState::new(), 483),
        ("A VCA", one(), vca(), 535),
        ("B VCA", b(Func::Env(EnvForm::Ad), 0.5), vca(), 597),
        ("B CURVE", env_b(Func::Env(EnvForm::Ad)), vca(), 598),
        ("B LFO", env_b(Func::Lfo(LfoForm::Free)), vca(), 570),
        // Billed as B LFO: the glide is not a term of its own.
        ("B GLIDE", env_b(Func::Lfo(LfoForm::Free)), vca(), 605),
        ("BURST AD", env_b(Func::Burst(EnvForm::Ad)), vca(), 673),
        ("BURST CYC", env_b(Func::Burst(EnvForm::Cycle)), vca(), 628),
        ("VEL VCA", one(), routed(&[ModSource::Vel]), 515),
        (
            "2 VCA",
            one(),
            routed(&[ModSource::Vel, ModSource::Note]),
            523,
        ),
        ("LFO VCA", one(), routed(&[ModSource::Lfo1]), 514),
        ("A SLIDE", one(), slide(), 568),
        ("B SLIDE", env_b(Func::Env(EnvForm::Ad)), slide(), 616),
        ("FOLD", fold, ModState::new(), 526),
        ("SOFT", drive, ModState::new(), 540),
        ("1 DEST", d1.0, d1.1, 486),
        ("FUNC LFO", fl.0, fl.1, 491),
        ("A LEVEL", one(), a_level, 548),
    ] {
        let billed = Voice::cost(&p, &ms).0;
        assert!(billed >= measured, "{name}: {billed} < {measured}");
    }
}

/// The MODS row (spec § Tests "Bench"), measured 668: 1 OP; ENV 2 type B,
/// ENV AD, SHAPE 0.8 → VCA; every source routed at 64; all three LFOs
/// FUNC; FOLD stored at 1, so the fold runs.
fn mods_row() -> (ParamSnapshot, ModState) {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::modulator::{EnvForm, EnvType, Func, LfoType};
    use chimera_core::params::{FilterParams, OutParams};
    let mut p = ParamSnapshot::for_engine(EngineType::Algo);
    for (i, op) in p
        .algo_mut()
        .expect("an ALGO Sound")
        .ops
        .iter_mut()
        .enumerate()
    {
        op.level = if i == 0 { 99 } else { 0 };
    }
    let e2 = &mut p.envelopes[1];
    (e2.env_type, e2.func.shape) = (EnvType::B, 0.8);
    e2.func.set_func(Func::Env(EnvForm::Ad));
    p.fx.set_type(FxType::Fold);
    p.fx.pots[0] = 1.0;
    for l in p.lfos.iter_mut() {
        l.lfo_type = LfoType::Func;
    }
    let routes = [
        (ModSource::Env1, chimera_core::modulation::CUTOFF),
        (ModSource::Env2, VCA),
        (
            ModSource::Env3,
            ParamAddr::new(BlockRef::Filter, FilterParams::RESONANCE),
        ),
        (
            ModSource::Lfo1,
            ParamAddr::new(BlockRef::Algo, AlgoParams::MORPH),
        ),
        (
            ModSource::Lfo2,
            ParamAddr::new(BlockRef::Filter, FilterParams::LEVEL),
        ),
        (
            ModSource::Lfo3,
            ParamAddr::new(BlockRef::VoiceFx, VoiceFxParams::P1),
        ),
        (
            ModSource::Vel,
            ParamAddr::new(BlockRef::Out, OutParams::VOLUME),
        ),
        (ModSource::Note, chimera_core::modulation::CUTOFF),
    ];
    let empty = chimera_core::mod_path::ModDestRegistry::new();
    let mut ms = ModState::from_registry(&empty, 8);
    for (s, a) in routes {
        assert!(ms.set_route_addr(s.index(), a, 64));
    }
    (p, ms)
}

/// The brief's MODS check: the voice's bill at or above the 668 read.
#[test]
fn the_model_bills_the_mods_row_high() {
    whole_bills();
    use ModRouting as M;
    let (p, ms) = mods_row();
    let billed = Voice::cost(&p, &ms);
    assert!(billed.0 >= 668, "{billed:?}");
    let func = M::FUNC + M::FUNC + M::FUNC;
    assert_eq!(
        billed,
        Voice::CHAIN_COST
            + AlgoEngine::cost(p.algo(), &UNROUTED)
            + M::BASE
            + M::CLAMP
            + M::ENV_B
            + M::CURVE
            + M::DEST_FIRST
            + Cost(5 * M::DEST.0)
            + func
            + FxType::Fold.cost()
            + FxType::Fold.ramp_cost()
            + LP24
            // CUTOFF and RES routed: the moving path, once, and NOTE's
            // swing down from 20 kHz through the open top; LEVEL routed.
            + chimera_core::dsp::filter::CLEAN_MOVE_COST
            + chimera_core::dsp::filter::CLEAN_OPEN_COST
            + chimera_core::dsp::filter::FILTER_LEVEL_COST
    );
}

fn voices_beside_fx(p: &AlgoParams) -> u32 {
    voices_at(CPU_HZ_REV_V, p)
}

/// ADR 0026, 0040: a one-operator patch gets every voice of the pool of
/// eight it was written for (and with the pool at twelve, ADR 0341, the
/// budget holds it to ten); the pool, not the budget, stopped it at eight.
#[test]
fn a_one_operator_patch_gets_every_voice() {
    let one = AlgoParams::single(chimera_core::dsp::algo::waves::WaveId::W1);
    let budget = SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0;
    let voice = Voice::CHAIN_COST.0 + ModRouting::BASE.0 + LP24.0 + cost(&one);
    let fits = (budget - FxBus::COST.0 - PART_FIRST.0) / voice;
    assert!(fits >= chimera_core::hw::BASE_VOICES as u32);
    assert_eq!(voices_beside_fx(&one), fits.min(MAX_VOICES as u32));
}
