// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// FX diet spec § Intent and ADR 0031: with the bus at 1,190 (BUS+V
/// 1,186 of 2026-10-26, the reverb's tail gate in it, ADR 0218; 1,494 with
/// the master tape) and the modulator pool's floor (`ModRouting::BASE`, 47) added,
/// the costliest patch (1,047, ADR 0343) gets six voices on rev V at 80 %
/// beside its Part's first voice, and four on rev Y, ADR 0026's floor,
/// without FOLD or DRIVE, at LP24 (its SVF term 0). ADR 0040: the budget,
/// not the eight-voice pool, is what stops it.
#[test]
fn the_costliest_patch_gets_six_voices_on_rev_v() {
    let p = a16_a17();
    assert_eq!(Voice::CHAIN_COST.0 + cost(&p), 1_000);
    assert_eq!(Voice::CHAIN_COST.0 + ModRouting::BASE.0 + cost(&p), 1_047);
    let plain = 1_047 + LP24.0;
    assert_eq!(cost(&costliest()), cost(&p), "no pair has more links");
    let bus = if TAPE { 1_494 } else { 1_255 };
    assert_eq!(FxBus::COST.0, bus, "{:?}", FxBus::COST);
    assert_eq!(voices_at(CPU_HZ_REV_V, &p), if TAPE { 5 } else { 6 });
    assert!(
        voices_at(CPU_HZ_REV_V, &p) < MAX_VOICES as u32,
        "the budget stops it short of the pool"
    );
    assert_eq!(voices_at(CPU_HZ_REV_Y, &p), 4);
    // ADR 0091: while ORBIT plays, its own block (171) and a five-note
    // burst (857) are reserved beside the bus: five on rev V
    // ((8,000 − 2,218) / 1,047 = 5.5). Stopped, six.
    use chimera_core::instrument::Instrument;
    use chimera_core::orbit::runner::OrbitRunner;
    let budget = SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0;
    let playing = FxBus::COST.0 + Instrument::BURST.0 + OrbitRunner::COST.0;
    assert_eq!((budget - playing) / 1_047, 5);
    // FOLD unrouted, and SOFT as read (90): no factory Sound has either.
    let fits = |hz, voice: u32| (SampleBudget::for_cpu(hz).as_cost().0 - FxBus::COST.0) / voice;
    let (fold, soft) = ((5, 4), (5, 4));
    for (ty, want) in [(FxType::Fold, fold), (FxType::Soft, soft)] {
        let v = plain + ty.cost().0;
        assert_eq!(
            (fits(CPU_HZ_REV_V, v), fits(CPU_HZ_REV_Y, v)),
            want,
            "{ty:?}"
        );
    }
}

/// CHOIR, TALK BASS, BREATH and VOX (factory 8–11) with their routes,
/// filters and drive keep the formant floor beside the tape on rev V (ADR
/// 0131).
#[test]
fn formant_sounds_keep_the_floor_with_their_routes() {
    for i in 8..12 {
        let s = chimera_core::factory::factory_sound(i).unwrap();
        let v = (SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0 - FxBus::COST_TAPE.0)
            / Voice::cost(&s.params, &s.mod_state).0;
        assert!(v >= FLOOR_VOICES_FORMANT, "F{i}: {v}");
    }
}

/// Spec § Intent and ADR 0031, 0040, 0124: billed as it plays (its routes,
/// FOLD and DRIVE in; all at LP24) beside the bus alone, every factory Sound
/// fits six voices on rev V at 80 % (ADR 0343) and five on rev Y; the TX and
/// single-oscillator Sounds all eight, MORPH PAD and KEYS seven (six with
/// the master tape). That is what ORBIT stopped admits. ADR 0091: while ORBIT
/// plays, its own block (171) and a five-note burst (857) are reserved too:
/// on rev V the TX Sounds get seven, MORPH six, SAW LEAD and SQR BASS eight
/// (with the tape: seven, seven, six, seven; MORPH five).
#[test]
fn every_factory_sound_gets_at_least_six_voices_on_rev_v() {
    whole_bills();
    use chimera_core::instrument::Instrument;
    use chimera_core::orbit::runner::OrbitRunner;
    // The single-oscillator Sounds (4, 5) are held by the budget, not the
    // pool, now that the pool is twelve (ADR 0341).
    const FITS: [u32; 8] = if TAPE {
        [8, 8, 7, 8, 10, 10, 6, 6]
    } else {
        [8, 8, 8, 8, 10, 10, 6, 6]
    };
    const ORBIT: [u32; 8] = if TAPE {
        [6, 6, 6, 6, 8, 8, 5, 5]
    } else {
        [7, 7, 6, 7, 9, 8, 5, 5]
    };
    for i in 0..8 {
        let s = chimera_core::factory::factory_sound(i).unwrap();
        let voice = Voice::cost(&s.params, &s.mod_state).0;
        let at = |hz, reserved: Cost| {
            let budget = SampleBudget::for_cpu(hz).as_cost().0;
            ((budget - reserved.0 - PART_FIRST.0) / voice).min(MAX_VOICES as u32)
        };
        assert_eq!(at(CPU_HZ_REV_V, FxBus::COST), FITS[i], "factory {i}");
        // ADR 0110's amp gate (6 more a voice) takes SQR BASS to four on rev Y
        // beside the master tape.
        let floor = if TAPE && i == 7 { 4 } else { 5 };
        assert!(
            at(CPU_HZ_REV_Y, FxBus::COST) >= floor,
            "factory {i} on rev Y"
        );
        let playing = FxBus::COST + Instrument::BURST + OrbitRunner::COST;
        assert_eq!(at(CPU_HZ_REV_V, playing), ORBIT[i], "factory {i}, ORBIT");
    }
}

/// MORPH does not matter: the plan runs the union's links at any MORPH.
#[test]
fn morph_does_not_change_the_cost() {
    let mut p = worst();
    let mid = cost(&p);
    for m in [0, 127] {
        p.morph = m;
        assert_eq!(cost(&p), mid);
    }
}

/// Every single step towards a bigger patch (an operator, feedback, a link)
/// never lowers the cost, from every algorithm pair.
#[test]
fn cost_is_monotonic_in_operators_links_and_feedback() {
    let base = AlgoParams::default();
    for a in 0..32u8 {
        for b in 0..32u8 {
            let mut p = base;
            p.try_set_algs(AlgoId::clamped(a), AlgoId::clamped(b))
                .unwrap();
            for op in p.ops.iter_mut() {
                (op.level, op.feedback) = (0, chimera_core::dsp::algo::params::Fdbk::OFF);
            }
            for i in 0..OPS {
                let before = cost(&p);
                p.ops[i].level = 1;
                let lit = cost(&p);
                assert!(lit > before, "op {i} on {a}/{b}");
                p.ops[i].feedback = chimera_core::dsp::algo::params::Fdbk::tx(1);
                assert!(cost(&p) > lit, "fb {i} on {a}/{b}");
            }
        }
    }
    // A link: A1 has none, A2 adds 6→1, A3 adds 6→2 as well; with B held,
    // a superset of links in A never costs less.
    let mut p = worst();
    for (from, to) in [(AlgoId::A1, AlgoId::A2), (AlgoId::A2, AlgoId::A3)] {
        p.try_set_algs(from, from).unwrap();
        let fewer = cost(&p);
        p.try_set_algs(to, p.algs().1).unwrap();
        assert!(cost(&p) > fewer, "{from:?} to {to:?}");
    }
}

/// Links are priced by their target: A17 is 6→5→4→3→2→1, so silencing
/// operator 1 drops the link 2→1, and silencing operator 6 (a source only)
/// drops none.
#[test]
fn links_are_priced_by_their_active_target() {
    let mut all = worst();
    all.try_set_algs(AlgoId::A17, AlgoId::A17).unwrap();
    for op in all.ops.iter_mut() {
        op.feedback = chimera_core::dsp::algo::params::Fdbk::OFF;
    }
    let (op, link) = (AlgoEngine::COST_OP.0, AlgoEngine::COST_LINK.0);
    let full = cost(&all);
    assert_eq!(full, AlgoEngine::COST_BASE.0 + 6 * op + 5 * link);
    let mut no_1 = all;
    no_1.ops[0].level = 0;
    assert_eq!(full - cost(&no_1), op + link, "4 links");
    let mut no_6 = all;
    no_6.ops[5].level = 0;
    assert_eq!(full - cost(&no_6), op, "5 links");
}

/// A route on a silent operator's LEVEL may lift it, so it is priced.
#[test]
fn a_routed_silent_operator_is_priced() {
    let mut p = worst();
    p.ops[5].level = 0;
    let mut routed = UNROUTED;
    let bare = AlgoEngine::cost(&p, &routed).0;
    routed[5] = true;
    assert_eq!(AlgoEngine::cost(&p, &routed).0, cost(&worst()));
    assert!(bare < cost(&worst()));
}
