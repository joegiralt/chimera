// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// VA INIT on the 2040 at VOICE `v` with FUZZ PRE.
fn fuzz_voice(v: K2040Voice) -> ParamSnapshot {
    let mut p = ParamSnapshot::for_engine(EngineType::Va);
    p.filter.set_kind(FilterKind::K2040);
    p.filter.voice = v;
    p.fx.set_type(FxType::Fuzz);
    p
}

/// FUZZ bills what the unit reads (FUZZ − 1 OP 244, ROUTING bench
/// 2026-10-22; ADR 0211) once the chain's bare bill is paid; it runs at
/// SUSTAIN 0 too.
#[test]
fn fuzz_is_billed_its_measured_cost() {
    let none = ModState::new();
    let mut off = fuzz_voice(K2040Voice::Rev2);
    off.fx.set_type(FxType::Off);
    let bare = Voice::cost(&off, &none);
    let mut p = fuzz_voice(K2040Voice::Rev2);
    assert_eq!(Voice::cost(&p, &none), bare + FxType::Fuzz.cost());
    p.fx.pots[0] = 0.0;
    assert_eq!(
        Voice::cost(&p, &none),
        bare + FxType::Fuzz.cost(),
        "SUSTAIN 0"
    );
    assert_eq!(FxType::Fuzz.cost(), Cost(245));
}

/// A route on a FUZZ pot adds the moving loop's excess over the steady one:
/// 123 instructions and 2 `vdiv` a sample, 225, less 175.
#[test]
fn fuzz_routed_adds_its_ramp() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    let none = ModState::new();
    let p = fuzz_voice(K2040Voice::Rev2);
    let bare = Voice::cost(&p, &none);
    let empty = chimera_core::mod_path::ModDestRegistry::new();
    let mut ms = ModState::from_registry(&empty, 8);
    let t = ms
        .push(ParamAddr::new(BlockRef::VoiceFx, VoiceFxParams::P2))
        .unwrap();
    ms.set_route(ModSource::Vel.index(), t, 1);
    assert_eq!(
        Voice::cost(&p, &ms),
        bare + FxType::Fuzz.ramp_cost() + ModRouting::DEST_FIRST
    );
    assert_eq!(FxType::Fuzz.ramp_cost(), Cost(50));
}

/// ADR 0211: FUZZ bills as it reads, over ADR 0156's old ceiling (271 −
/// 95): a FUZZ Part, meant for mono and bass, gets fewer voices. VA INIT on
/// the 2040 with FUZZ, beside the reserve on rev V: REV2 and EXP; REV2's
/// sixth needs MIX under its worst voice (ADR 0218).
#[test]
fn a_fuzz_part_gets_the_voices_its_reading_allows() {
    whole_bills();
    let none = ModState::new();
    let room = SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0 - reserved();
    let at = |v| room / Voice::cost(&fuzz_voice(v), &none).0;
    assert_eq!((at(K2040Voice::Rev2), at(K2040Voice::Exp)), FUZZ_VOICES);
}
/// At VA's lowest notes (ADR 0405); (6, 5) at its top.
const FUZZ_VOICES: (u32, u32) = (6, 6);

/// ADR 0168, 0192: STABILITY bills `STAB_COST` (5, the unit's 4) on the 2040, LADDER and
/// SEM below 1 or routed, and nothing at 1, so a stable Sound's bill is today's; CLEAN
/// and DIRTY never read it. INIT's Prophet setting keeps INIT VA's voices
/// on every room.
#[test]
fn stability_bills_the_four_pole_kinds_below_one() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::filter::stability::STAB_COST;
    use chimera_core::params::FilterParams;
    use chimera_core::preset::Sound;
    assert_eq!(STAB_COST, Cost(5));
    let stab = ParamAddr::new(BlockRef::Filter, FilterParams::STAB);
    let lfo = routes(&[(ModSource::Lfo1, stab, 40)]);
    for kind in FilterKind::BUILT {
        let mut p = on(kind);
        let base = Voice::cost(&p, &ModState::new());
        p.filter.stability = 0.5;
        let extra = if kind.has_chip() {
            STAB_COST
        } else {
            Cost::ZERO
        };
        assert_eq!(Voice::cost(&p, &ModState::new()), base + extra, "{kind:?}");
        // Routed, over the route's own bill (CLEAN's, which reads none).
        p.filter.stability = 1.0;
        let routed = |p: &ParamSnapshot| Voice::cost(p, &lfo).0 - Voice::cost(p, &routes(&[])).0;
        assert_eq!(
            routed(&p) - routed(&on(FilterKind::Svf)),
            extra.0,
            "{kind:?} routed"
        );
    }
    let rooms = [
        SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0 - reserved(),
        SampleBudget::for_cpu(CPU_HZ_REV_Y).as_cost().0 - reserved(),
    ];
    let init = Sound::init(EngineType::Va).params;
    let stable = {
        let mut p = init.clone();
        p.filter.stability = 1.0;
        p
    };
    let at = |p: &ParamSnapshot| rooms.map(|r| r / Voice::cost(p, &ModState::new()).0);
    assert_eq!(at(&init), at(&stable));
}

/// ADR 0190: FB bills its loop, `FB_COST`, on every TYPE when stored off
/// 0 or routed, with the moving path it runs on unless a route already
/// bills it; at 0 a voice's bill is today's.
#[test]
fn fb_bills_its_loop_and_the_moving_path() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::filter::FB_COST;
    use chimera_core::params::FilterParams;
    // The unit reads DIRTY FB 112 over DIRTY (2026-10-22); the 2040's FB
    // 192 over its row, 65 of it the moving bill (2026-10-26, ADR 0249).
    assert_eq!(FB_COST, Cost(130));
    let fb = ParamAddr::new(BlockRef::Filter, FilterParams::FB);
    for kind in FilterKind::BUILT {
        let mut p = on(kind);
        let none = ModState::new();
        let base = Voice::filter_cost(&p, &none);
        p.filter.fb = 0.5;
        assert_eq!(
            Voice::filter_cost(&p, &none),
            base + kind.move_cost() + FB_COST + kind.open_cost(),
            "{kind:?}"
        );
        // A CUTOFF route already bills the moving path, and at INIT's 20
        // kHz CLEAN's open top (ADR 0371): FB adds its loop.
        let lfo = cutoff_lfo(20);
        let moving = Voice::filter_cost(&on(kind), &lfo);
        assert_eq!(
            Voice::filter_cost(&p, &lfo),
            moving + FB_COST,
            "{kind:?} routed"
        );
        // Routed FB at 0 stored bills it too.
        p.filter.fb = 0.0;
        let r = routes(&[(ModSource::Lfo1, fb, 40)]);
        assert_eq!(
            Voice::filter_cost(&p, &r),
            base + kind.move_cost() + FB_COST + kind.open_cost(),
            "{kind:?} FB routed"
        );
    }
}

/// ADR 0192: SEM bills what the unit reads (private #726, ROUTING bench
/// 2026-10-22): steady 9 over CLEAN LP4, 10; its moving path 47 over its
/// steady, 50, and with CLEAN's stepped CUTOFF (2026-10-26, ADR 0249) 70.
/// Its voices against CLEAN's and LADDER's, ALGO INIT and
/// VA INIT, steady and with a CUTOFF LFO, on rev V and rev Y beside the
/// reserve (ALGO / VA, steady / moving).
#[test]
fn sem_bills_its_count_and_its_voices() {
    whole_bills();
    assert_eq!(SEM_COST, Cost(10));
    assert_eq!(SEM_MOVE_COST, Cost(70));
    let rooms = [
        SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0 - reserved(),
        SampleBudget::for_cpu(CPU_HZ_REV_Y).as_cost().0 - reserved(),
    ];
    let voices = |e: EngineType, k: FilterKind, mods: &ModState| {
        let mut p = ParamSnapshot::for_engine(e);
        p.filter.set_kind(k);
        let c = Voice::cost(&p, mods).0;
        rooms.map(|r| (r / c).min(MAX_VOICES as u32))
    };
    let still = ModState::new();
    let lfo = cutoff_lfo(64);
    let mut table = Vec::new();
    for k in [
        FilterKind::Svf,
        FilterKind::K2040,
        FilterKind::Ladder,
        FilterKind::Sem,
    ] {
        let row = [
            voices(EngineType::Algo, k, &still),
            voices(EngineType::Algo, k, &lfo),
            voices(EngineType::Va, k, &still),
            voices(EngineType::Va, k, &lfo),
        ];
        println!(
            "{k:?}: ALGO {:?} / {:?}, VA {:?} / {:?} (rev V, rev Y)",
            row[0], row[1], row[2], row[3]
        );
        table.push(row);
    }
    assert_eq!(
        table[3],
        // VA moving on SEM: 8 on rev V at 80 % (ADR 0343), 9 at its
        // lowest notes (ADR 0405).
        [[7, 5], [6, 4], [10, 8], [9, 7]],
        "SEM: ALGO steady, moving; VA steady, moving"
    );
}

/// GRAIN (ADR 0202) bills `GRAIN_COST` beside the bus while TYPE is GRAIN,
/// as a reverb TYPE bills its extra; TAPE bills nothing more. Each
/// engine's INIT keeps every voice it had under TAPE but one at most, and
/// never fewer than the floor, at rev V and rev Y.
#[test]
fn grain_bills_its_cost_and_keeps_the_voices() {
    use chimera_core::dsp::delay::{DelayParams, DelayType, GRAIN_COST, extra_cost};
    let grain = DelayParams::DEFAULT.with(DelayParams::TYPE, DelayType::Grain.value());
    assert_eq!(extra_cost(&DelayParams::DEFAULT), Cost::ZERO);
    assert_eq!(extra_cost(&grain), GRAIN_COST);
    for hz in [CPU_HZ_REV_V, CPU_HZ_REV_Y] {
        let budget = SampleBudget::for_cpu(hz).as_cost().0 - FxBus::COST.0 - CONTROL_RESERVE.0;
        for e in EngineType::PLAYABLE {
            let v = voice_cost(e).0;
            let tape = (budget / v).min(MAX_VOICES as u32);
            let with = ((budget - GRAIN_COST.0) / v).min(MAX_VOICES as u32);
            println!("{hz} {e:?}: TAPE {tape} voices, GRAIN {with}, budget {budget} voice {v}");
            assert!(with + 1 >= tape, "{e:?} at {hz}: {tape} to {with}");
            // DRUM bills each hit its machine (private #951): a kit's light hits
            // keep many voices, its costliest machine only 2–3 (the unit's
            // reading × 1.1). No DRUM floor is decided yet: ADR 0202 lists
            // ALGO, MODAL and VA only.
            if e != EngineType::Drum {
                assert!(with >= FLOOR_VOICES, "{e:?} at {hz}: {with}");
            }
        }
    }
}

/// ADR 0195: the VCA's gate bills `LPG_COST` (`chimera-tools loop-count` on the
/// `filter-probes` ELF, `lpg_probe`) only while LPG, DECAY or STRIKE is
/// above 0 or routed; at 0 a voice costs what it did. Its voices with SEM
/// and the 2040 in front, ALGO INIT and VA INIT, on rev V and rev Y beside
/// the reserve.
#[test]
fn the_gate_bills_only_when_up_and_its_voices() {
    whole_bills();
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::lpg::LPG_COST;
    use chimera_core::params::OutParams;
    let rooms = [
        SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0 - reserved(),
        SampleBudget::for_cpu(CPU_HZ_REV_Y).as_cost().0 - reserved(),
    ];
    let still = ModState::new();
    for e in [EngineType::Algo, EngineType::Va] {
        let p = ParamSnapshot::for_engine(e);
        let base = Voice::cost(&p, &still);
        for k in 0..3 {
            let mut q = p.clone();
            match k {
                0 => q.out.gate[0] = 1.0 / 128.0,
                1 => q.out.gate[1] = 1.0 / 128.0,
                _ => q.out.gate[2] = 1.0 / 128.0,
            }
            assert_eq!(Voice::cost(&q, &still), base + LPG_COST, "{e:?} knob {k}");
        }
        let lfo = {
            let mut m = ModState::with_sources(2);
            let a = ParamAddr::new(BlockRef::Out, OutParams::LPG);
            assert!(m.set_route_addr(1, a, 64));
            m
        };
        // Routed, it bills as stored above 0.
        let mut q = p.clone();
        q.out.gate[0] = 0.5;
        assert_eq!(Voice::cost(&p, &lfo), Voice::cost(&q, &lfo), "{e:?} routed");
    }
    let voices = |e: EngineType, k: FilterKind, on: bool| {
        let mut p = ParamSnapshot::for_engine(e);
        p.filter.set_kind(k);
        if on {
            p.out.gate[0] = 1.0;
        }
        let c = Voice::cost(&p, &still).0;
        rooms.map(|r| (r / c).min(MAX_VOICES as u32))
    };
    let mut table = Vec::new();
    for k in [FilterKind::Sem, FilterKind::K2040] {
        for on in [false, true] {
            let row = [
                voices(EngineType::Algo, k, on),
                voices(EngineType::Va, k, on),
            ];
            println!(
                "{k:?} gate {on}: ALGO {:?}, VA {:?} (rev V, rev Y)",
                row[0], row[1]
            );
            table.push(row);
        }
    }
    assert_eq!(table, GATE_VOICES, "SEM off, on; 2040 off, on");
}

/// SEM off, on; the 2040 off, on: ALGO and VA (at its lowest notes, ADR
/// 0405), rev V and rev Y.
const GATE_VOICES: [[[u32; 2]; 2]; 4] = [
    [[7, 5], [10, 8]],
    [[6, 4], [8, 6]],
    [[6, 4], [9, 7]],
    [[5, 4], [8, 6]],
];

/// A route on VA's WAVE bills its worst block's segment crossing (VA WAVE
/// − VA over the MODE's bill: 883b, ADR 0262; the 0.4 unit, ADR 0343); WAVE
/// still bills nothing.
#[test]
fn a_wave_route_bills_its_crossing() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::dsp::va::VaParams;
    let p = ParamSnapshot::for_engine(EngineType::Va);
    let still = EngineSlot::cost(&p, &ModState::with_sources(MAX_MOD_SOURCES));
    for wave in [VaParams::WAVE1, VaParams::WAVE2] {
        let mut m = ModState::with_sources(MAX_MOD_SOURCES);
        assert!(m.set_route_addr(
            ModSource::Lfo1.index(),
            ParamAddr::new(BlockRef::Va, wave),
            64
        ));
        assert_eq!(EngineSlot::cost(&p, &m), still + Cost(80));
    }
}
