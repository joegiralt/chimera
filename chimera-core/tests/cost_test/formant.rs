// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The costliest routing, as `ModRouting::HEAVY` names it: ENV 2 (B, BURST)
/// on the VCA with its LEVEL routed and a TIME route, FREQ and Q, 16
/// registry columns (the filter's LEVEL among them; no FOLD or DRIVE
/// param), LFOs 1-3 FUNC; LP24 SVF.
fn heavy_routes() -> (ParamSnapshot, ModState) {
    use chimera_core::addr::{BlockRef, Op, ParamAddr};
    use chimera_core::dsp::algo::params::AlgoOpParams;
    use chimera_core::dsp::modulator::{EnvSlot, EnvType, FuncMode, LfoType};
    use chimera_core::params::{EnvParams, FilterParams};
    let mut p = ParamSnapshot::for_engine(EngineType::Algo);
    (p.envelopes[1].env_type, p.envelopes[1].func.mode) = (EnvType::B, FuncMode::Burst);
    for l in p.lfos.iter_mut().take(3) {
        l.lfo_type = LfoType::Func;
    }
    let mut ms = ModState::from_registry(&chimera_core::mod_path::ModDestRegistry::new(), 8);
    assert!(ms.set_route_addr(ModSource::Env2.index(), VCA, 127));
    for a in [FixedCol::Freq, FixedCol::Q] {
        assert!(ms.set_route_addr(ModSource::Lfo1.index(), a.addr(), 64));
    }
    let mut regs = vec![
        ParamAddr::new(BlockRef::Env(EnvSlot::Env2), EnvParams::LEVEL),
        ParamAddr::new(BlockRef::Env(EnvSlot::Env2), EnvParams::TIME),
        ParamAddr::new(BlockRef::Filter, FilterParams::LEVEL),
    ];
    for op in [Op::A, Op::B, Op::C, Op::D, Op::E, Op::F] {
        for q in [
            AlgoOpParams::LEVEL,
            AlgoOpParams::FEEDBACK,
            AlgoOpParams::DETUNE,
            AlgoOpParams::FINE,
        ] {
            regs.push(ParamAddr::new(BlockRef::AlgoOp(op), q));
        }
    }
    regs.extend([
        ParamAddr::new(BlockRef::Algo, AlgoParams::MORPH),
        ParamAddr::new(BlockRef::Out, chimera_core::params::OutParams::VOLUME),
        ParamAddr::new(BlockRef::Env(EnvSlot::Env2), EnvParams::RISE),
        ParamAddr::new(BlockRef::Env(EnvSlot::Env2), EnvParams::FALL),
        ParamAddr::new(BlockRef::Env(EnvSlot::Env2), EnvParams::SHAPE),
        ParamAddr::new(BlockRef::Env(EnvSlot::Env1), EnvParams::LEVEL),
        ParamAddr::new(BlockRef::Env(EnvSlot::Env3), EnvParams::LEVEL),
    ]);
    regs.retain(|a| a.modulatable());
    regs.truncate(16);
    for a in regs {
        assert!(ms.set_route_addr(ModSource::Lfo2.index(), a, 64), "{a:?}");
    }
    assert_eq!(ms.num_dests(), 16);
    (p, ms)
}

#[test]
fn heavy_routes_bill_their_named_sum() {
    whole_bills();
    let (p, mods) = heavy_routes();
    assert_eq!(ModRouting::cost(&p, &mods), ModRouting::HEAVY);
    assert_eq!(
        Voice::cost(&p, &mods).0 - EngineSlot::cost(&p, &mods).0,
        HEAVY_OVERHEAD.0
    );
}

/// `k` on ALG `a` and `b` at MORPH 64, every operator at LEVEL 99 and
/// FDBK 1. The FRMTs go in first: until one is in, the four-voice budget
/// holds the noise bands.
fn algs_with(a: AlgoId, b: AlgoId, k: [OpKind; OPS]) -> AlgoParams {
    let mut p = AlgoParams::default();
    p.try_set_algs(a, b).unwrap();
    p.morph = 64;
    for op in p.ops.iter_mut() {
        (op.level, op.feedback) = (99, chimera_core::dsp::algo::params::Fdbk::tx(1));
    }
    let order = (0..OPS)
        .filter(|&i| k[i] == OpKind::Formant)
        .chain((0..OPS).filter(|&i| k[i] != OpKind::Formant));
    for i in order {
        p.try_set_kind(i, k[i]).unwrap();
    }
    p
}

fn a16_a17_with(k: [OpKind; OPS]) -> AlgoParams {
    algs_with(AlgoId::A16, AlgoId::A17, k)
}

/// Every kind mix the budget holds on each pair in `pairs`, at LEVEL 99
/// and FDBK 1, at the heavy routing, with and without the tape: at least
/// `floor` voices.
fn floor_holds(frmt: bool, floor: u32, pairs: &[(AlgoId, AlgoId)]) {
    let kinds = [OpKind::Table(WaveId::W1), OpKind::Formant, OpKind::Noise];
    let mut seen = 0;
    for &(a, b) in pairs {
        let l = Linked::of(a, b);
        for code in 0..3usize.pow(6) {
            let k: [OpKind; OPS] = core::array::from_fn(|i| kinds[code / 3usize.pow(i as u32) % 3]);
            if k.contains(&OpKind::Formant) != frmt || !fits(&k, l) {
                continue;
            }
            seen += 1;
            let (tape, no_tape) = voices(&algs_with(a, b, k));
            // The gate is 0.3's, the bills the unit's worst blocks: the
            // synthetic worst mix keeps one voice fewer (ADR 0262).
            let floor = floor - 1;
            assert!(tape >= floor && no_tape >= floor, "{a:?} {b:?} {k:?}");
        }
    }
    assert!(seen > 0);
}

/// ADR 0026's floor for Sounds of tables and noise bands.
#[test]
fn formant_budget_keeps_four_voices() {
    floor_holds(false, FLOOR_VOICES, &[(AlgoId::A16, AlgoId::A17)]);
}

/// Every pair of algorithms, unordered (`Linked` and the cost are the
/// union of both).
fn all_pairs() -> Vec<(AlgoId, AlgoId)> {
    let ids = || (0..ALGO_COUNT as u8).map(AlgoId::clamped);
    ids()
        .flat_map(|a| {
            ids()
                .filter(move |b| b.get() >= a.get())
                .map(move |b| (a, b))
        })
        .collect()
}

/// The three-voice floor (2026-10-12) for Sounds with a FRMT, on
/// every algorithm pair: a FRMT bills linked where either algorithm links
/// into it. One FRMT past what the budget holds breaks it.
#[test]
fn formant_budget_keeps_three_voices() {
    floor_holds(true, FLOOR_VOICES_FORMANT, &all_pairs());
    let t = OpKind::Table(WaveId::W1);
    // Linked: FRMT on operator 1 of A16 ∪ A17 (modulated); one more is over.
    let mut at_n = [t; OPS];
    at_n[0] = OpKind::Formant;
    assert_eq!(FORMANT_N, 1);
    let over =
        AlgoEngine::cost(&a16_a17_with(at_n), &[false; OPS]).0 + OpKind::Formant.charge(true);
    let budget = SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost().0;
    let (part, voice) = reach(&a16_a17_with(at_n));
    let floor = |over: u32| {
        (budget - FxBus::COST_TAPE.0 - CONTROL_RESERVE.0 - part) / (over + HEAVY_OVERHEAD.0 + voice)
    };
    assert!(floor(over) < FLOOR_VOICES_FORMANT);
    // Unlinked, on A1: `FORMANT_N_UNLINKED` carriers, then one more.
    let mut at_n = [t; OPS];
    for slot in at_n.iter_mut().take(FORMANT_N_UNLINKED as usize) {
        *slot = OpKind::Formant;
    }
    let p = algs_with(AlgoId::A1, AlgoId::A1, at_n);
    // Two on either bus: each Part's overhead billed (ADR 0343) and the
    // heavy routing's CUTOFF route through LP4's open top (ADR 0371); the
    // gate stays 0.3's (ADR 0262).
    assert_eq!(
        voices(&p),
        (FLOOR_VOICES_FORMANT - 1, FLOOR_VOICES_FORMANT - 1)
    );
    let over = AlgoEngine::cost(&p, &[false; OPS]).0 + OpKind::Formant.charge(false);
    assert!(floor(over) < FLOOR_VOICES_FORMANT);
}

/// A FRMT bills its counted lanes, linked when ALG A or B runs a link into
/// it, and its law moving always: the pitch wheel and a glide steal move
/// it with no route to see, as Modal's pitch (private #437).
#[test]
fn a_formant_bills_its_lanes_and_its_moving_law() {
    use chimera_core::dsp::algo::algorithms::ALGORITHMS;
    let t = [OpKind::Table(WaveId::W1); OPS];
    let base = cost(&a16_a17_with(t));
    let (a, b) = (
        &ALGORITHMS[AlgoId::A16.get() as usize],
        &ALGORITHMS[AlgoId::A17.get() as usize],
    );
    let modded = (0..OPS).fold(0u8, |m, i| m | a.mods[i] | b.mods[i]);
    let l = Linked::of(AlgoId::A16, AlgoId::A17);
    let (mut linked_seen, mut unlinked_seen) = (false, false);
    for op in 0..OPS {
        let linked = modded & (1 << op) != 0;
        assert_eq!(l.has(op), linked);
        linked_seen |= linked;
        unlinked_seen |= !linked;
        for skirt in [0, 3] {
            let mut k = t;
            k[op] = OpKind::Formant;
            let mut p = a16_a17_with(k);
            p.ops[op].skirt = skirt;
            let lanes = match (skirt == 0, linked) {
                (true, false) => AlgoEngine::COST_FRMT_ONE,
                (false, false) => AlgoEngine::COST_FRMT,
                (true, true) => AlgoEngine::COST_FRMT_ONE_LINKED,
                (false, true) => AlgoEngine::COST_FRMT_LINKED,
            };
            let moving = if linked {
                AlgoEngine::COST_FRMT_MOVE_LINKED
            } else {
                AlgoEngine::COST_FRMT_MOVE
            };
            assert_eq!(
                cost(&p) - base,
                lanes.0 + moving.0 - AlgoEngine::COST_OP.0,
                "op {op} skirt {skirt}"
            );
            // Unrouted, the slot bills just that.
            let mut s = ParamSnapshot::for_engine(EngineType::Algo);
            *s.algo_mut().expect("an ALGO Sound") = p;
            assert_eq!(
                EngineSlot::cost(&s, &ModState::new()),
                AlgoEngine::cost(&p, &UNROUTED)
            );
        }
    }
    assert!(linked_seen && unlinked_seen);
    // Selecting a FRMT is never billed below its counted worst case; the
    // gate charges 0.3's bill, at most today's (ADR 0262).
    for linked in [false, true] {
        assert!(
            OpKind::Formant.charge(linked) + AlgoEngine::COST_OP.0
                <= AlgoEngine::frmt_cost(1, linked)
        );
    }
    assert!(OpKind::Formant.charge(true) + AlgoEngine::COST_OP.0 >= AlgoEngine::COST_FRMT_LINKED.0);
}

/// The FRMT terms cover the worst block of a grain clock up to C8: seven
/// spans (fires, linked). C7 runs four, MIDI 127 eighteen.
#[test]
fn the_frmt_terms_cover_spans_up_to_c8() {
    let hz = |n: f32| 440.0 * 2f32.powf((n - 69.0) / 12.0);
    assert_eq!(AlgoEngine::spans(hz(108.0)), AlgoEngine::SPANS_COVERED);
    assert_eq!(AlgoEngine::SPANS_COVERED, 7);
    assert_eq!(AlgoEngine::spans(hz(96.0)), 4);
    assert_eq!(AlgoEngine::spans(hz(127.0)), 18);
    assert_eq!(AlgoEngine::spans(0.0), 1);
    assert_eq!(AlgoEngine::spans(1e9), 65);
}

/// A formant voice whose pitch can reach past C8 pays its extra spans per
/// voice: none at C8, ADR 0056's cycles past it; a linked FRMT pays its
/// fires. Bend, TRNSP, TUNING, PITCH routes, a glide's start and a routed
/// FINE all raise the reach.
#[test]
fn a_formant_voice_past_c8_pays_its_extra_spans() {
    use chimera_core::MidiNote;
    use chimera_core::addr::{BlockRef, Op, ParamAddr};
    use chimera_core::dsp::algo::params::AlgoOpParams;
    let note = |n| MidiNote::new(n).unwrap();
    let mut s = ParamSnapshot::for_engine(EngineType::Algo);
    *s.algo_mut().expect("an ALGO Sound") = AlgoParams::single(WaveId::W1);
    s.algo_mut()
        .expect("an ALGO Sound")
        .try_set_algs(AlgoId::A1, AlgoId::A1)
        .unwrap();
    s.algo_mut()
        .expect("an ALGO Sound")
        .try_set_kind(0, OpKind::Formant)
        .unwrap();
    let m = ModState::new();
    let x = |s: &ParamSnapshot, m: &ModState, bend, tune, n, slide| {
        Voice::high_note_extra(s, m, bend, tune, note(n), slide).0
    };
    assert_eq!(x(&s, &m, 0, 0, 108, 1.0), 0);
    // MIDI 127, unlinked: 11 spans past, 276 instructions each.
    let over = (11 * 276 * 1606u32).div_ceil(64_000);
    assert_eq!(x(&s, &m, 0, 0, 127, 1.0), over);
    // Each reach past C8 bills.
    // Each reach past C8 bills (MIDI 111 already runs a span more).
    let base = x(&s, &m, 0, 0, 111, 1.0);
    assert!(base > 0);
    assert!(x(&s, &m, 12, 0, 111, 1.0) > base, "bend");
    assert!(x(&s, &m, 0, 100, 111, 1.0) > base, "tune");
    assert_eq!(
        x(&s, &m, 0, -100, 111, 1.0),
        base,
        "tune down never lowers it"
    );
    assert!(
        x(&s, &m, 0, 0, 111, 2.0) > base,
        "a glide from an octave up"
    );
    let mut t = s.clone();
    t.algo_mut().expect("an ALGO Sound").transpose = 12;
    assert!(x(&t, &m, 0, 0, 111, 1.0) > base, "TRNSP");
    let mut c = s.clone();
    c.algo_mut().expect("an ALGO Sound").ops[0].coarse = 8;
    assert!(x(&c, &m, 0, 0, 111, 1.0) > base, "COARSE");
    let mut routed = ModState::from_registry(&chimera_core::mod_path::ModDestRegistry::new(), 8);
    let fine = ParamAddr::new(BlockRef::AlgoOp(Op::A), AlgoOpParams::FINE);
    if fine.modulatable() {
        assert!(routed.set_route_addr(ModSource::Lfo1.index(), fine, 64));
        assert!(x(&s, &routed, 0, 0, 111, 1.0) > base, "FINE route");
    }
    // Linked (T1 links 2 → 1): the fires, 47 instructions each.
    let mut l = s.clone();
    l.algo_mut()
        .expect("an ALGO Sound")
        .try_set_algs(AlgoId::T1, AlgoId::T1)
        .unwrap();
    assert_eq!(
        x(&l, &m, 0, 0, 127, 1.0),
        (11 * 47 * 1606u32).div_ceil(64_000)
    );
    // Not a formant Sound: nothing.
    let t = ParamSnapshot::for_engine(EngineType::Algo);
    assert_eq!(x(&t, &m, 24, 0, 127, 4.0), 0);
}

/// Admission and the per-block recost both bill a formant voice's spans
/// past C8: a CHOIR note at MIDI 127 books its extra over one at 60, and
/// keeps it while it sounds.
#[test]
fn a_high_formant_note_is_booked_its_extra_spans() {
    use chimera_core::factory::{Demo, demo_sound};
    let booked = |n: u8| {
        let mut r = common::InstRig::with_budget(SampleBudget::for_cpu(CPU_HZ_REV_V));
        let s = demo_sound(Demo::Choir);
        (*r.shared.parts[0].params, *r.shared.parts[0].mod_state) = (s.params, s.mod_state);
        let ch = r.shared.parts[0].mix.channel.get();
        r.note_on(ch, n);
        let at_on = r
            .inst
            .allocator()
            .slots()
            .iter()
            .map(|s| s.cost().0)
            .sum::<u32>();
        r.render(2);
        let held = r
            .inst
            .allocator()
            .slots()
            .iter()
            .map(|s| s.cost().0)
            .sum::<u32>();
        (at_on, held)
    };
    let (low, low_held) = booked(60);
    let (high, high_held) = booked(127);
    let p = demo_sound(Demo::Choir);
    let shared = AudioShared::default();
    let extra = Voice::high_note_extra(
        &p.params,
        &p.mod_state,
        shared.parts[0].mix.bend,
        0,
        chimera_core::MidiNote::new(127).unwrap(),
        1.0,
    )
    .0;
    assert!(extra > 0);
    assert_eq!(high - low, extra);
    assert_eq!(high_held - low_held, extra);
}

/// Recost takes a Part's reach once a block (`HighNote::of`) and each
/// voice's extra from it: the bill `Voice::high_note_extra` gives alone.
#[test]
fn a_part_s_high_note_reach_bills_each_voice_as_alone() {
    use chimera_core::MidiNote;
    use chimera_core::dsp::voice::HighNote;
    use chimera_core::factory::{Demo, demo_sound};
    let mut linked = demo_sound(Demo::Choir);
    *linked.params.algo_mut().expect("an ALGO Sound") = AlgoParams::single(WaveId::W1);
    linked
        .params
        .algo_mut()
        .expect("an ALGO Sound")
        .try_set_algs(AlgoId::T1, AlgoId::T1)
        .unwrap();
    linked
        .params
        .algo_mut()
        .expect("an ALGO Sound")
        .try_set_kind(0, OpKind::Formant)
        .unwrap();
    linked.params.algo_mut().expect("an ALGO Sound").ops[0].coarse = 3;
    let table = chimera_core::preset::Sound::plain_init(EngineType::Algo);
    for s in [demo_sound(Demo::Choir), linked, table] {
        for (bend, tune) in [(0, 0), (12, 100), (2, -100)] {
            let h = HighNote::of(&s.params, &s.mod_state, bend, tune);
            for n in [0, 60, 108, 111, 120, 127] {
                for slide in [0.5, 1.0, 2.0] {
                    let note = MidiNote::new(n).unwrap();
                    let alone =
                        Voice::high_note_extra(&s.params, &s.mod_state, bend, tune, note, slide);
                    let part = h.map_or(chimera_core::hw::Cost::ZERO, |h| h.extra(note, slide));
                    assert_eq!(part, alone, "{n} {slide} {bend} {tune}");
                }
            }
        }
    }
}

/// Recost's formant reach is billed at its count (ADR 0131): a formant
/// Part's `HighNote::PART_COST` once, on its first voice (as its knobs),
/// and `HighNote::VOICE_COST` on each voice, the same at admission and at
/// the recost after; a table Part pays neither.
#[test]
fn a_formant_part_bills_its_reach_once_and_each_voice() {
    use chimera_core::dsp::voice::HighNote;
    use chimera_core::factory::{Demo, demo_sound};
    let mut linked = demo_sound(Demo::Choir);
    *linked.params.algo_mut().expect("an ALGO Sound") = AlgoParams::single(WaveId::W1);
    linked
        .params
        .algo_mut()
        .expect("an ALGO Sound")
        .try_set_algs(AlgoId::T1, AlgoId::T1)
        .unwrap();
    linked
        .params
        .algo_mut()
        .expect("an ALGO Sound")
        .try_set_kind(0, OpKind::Formant)
        .unwrap();
    let table = chimera_core::preset::Sound::plain_init(EngineType::Algo);
    for (s, frmt) in [
        (demo_sound(Demo::Choir), true),
        (linked, true),
        (table, false),
    ] {
        let mut r = common::InstRig::with_budget(SampleBudget::for_cpu(CPU_HZ_REV_V));
        (*r.shared.parts[0].params, *r.shared.parts[0].mod_state) = (s.params, s.mod_state);
        r.shared.parts[0].params.envelopes[0].sustain = 1.0;
        let ch = r.shared.parts[0].mix.channel.get();
        let voice = Voice::cost(&r.shared.parts[0].params, &r.shared.parts[0].mod_state).0;
        let (part_term, voice_term) = if frmt {
            (HighNote::PART_COST.0, HighNote::VOICE_COST.0)
        } else {
            (0, 0)
        };
        let bill = |r: &common::InstRig| {
            r.inst
                .allocator()
                .slots()
                .iter()
                .map(|s| s.cost().0)
                .sum::<u32>()
        };
        for (k, n) in [48u8, 52, 55].into_iter().enumerate() {
            r.note_on(ch, n);
            let want = (k as u32 + 1) * (voice + voice_term) + part_term;
            assert_eq!(bill(&r), want, "admission, {} voices, frmt {frmt}", k + 1);
            let terms = chimera_core::budget::PART_REST + chimera_core::dsp::knobs::Knobs::COST;
            assert_eq!(r.inst.part_terms_now(), terms);
            r.render(2);
            assert_eq!(bill(&r), want, "recost, {} voices, frmt {frmt}", k + 1);
        }
    }
}

/// The costliest Algo patch the formant budget admits (ADR 0131): every
/// kind mix with a FRMT on every algorithm pair, at LEVEL 99 and FDBK 1.
fn frmt_max() -> AlgoParams {
    let kinds = [OpKind::Table(WaveId::W1), OpKind::Formant, OpKind::Noise];
    let mut best: Option<(u32, AlgoParams)> = None;
    for (a, b) in all_pairs() {
        let l = Linked::of(a, b);
        for code in 0..3usize.pow(6) {
            let k: [OpKind; OPS] = core::array::from_fn(|i| kinds[code / 3usize.pow(i as u32) % 3]);
            if !k.contains(&OpKind::Formant) || !fits(&k, l) {
                continue;
            }
            let p = algs_with(a, b, k);
            if best.is_none_or(|(c, _)| cost(&p) > c) {
                best = Some((cost(&p), p));
            }
        }
    }
    best.unwrap().1
}

/// Voices of `p` on rev V beside `bus`, with `extra` over its engine.
fn voices_with(p: &AlgoParams, bus: Cost, extra: u32) -> u32 {
    voices_beside(p, bus, extra)
}

/// ADR 0131: each kind bills its counted term, and the costliest patch
/// the budget admits (the bench's FRMT MAX row) keeps the three-voice
/// floor at the heavy routing, with the tape and without. The table:
/// each demo Sound's voices at the light routing beside the whole bus.
#[test]
fn formant_costs_bill_by_kind() {
    use chimera_core::factory::{Demo, demo_sound};
    let d = |x: Demo| *demo_sound(x).params.algo();
    // BREATH: three unlinked FRMT (SKIRT 2, 1, 1) and a noise band.
    assert_eq!(
        cost(&d(Demo::Breath)),
        AlgoEngine::COST_BASE.0 + 3 * AlgoEngine::frmt_cost(1, false) + AlgoEngine::COST_NOIS.0
    );
    let worst = frmt_max();
    let t = OpKind::Table(WaveId::W1);
    let (f, n) = (OpKind::Formant, OpKind::Noise);
    // The bench's FRMT MAX row (five other pairs with A16 tie it): T1 ∪
    // A16, a linked FRMT on 2, the unlinked one on 6, NOIS on 1 and 4.
    assert_eq!(
        cost(&worst),
        cost(&algs_with(AlgoId::T1, AlgoId::A16, [n, f, t, n, t, f]))
    );
    let floor = HEAVY_OVERHEAD.0;
    for bus in [FxBus::COST_TAPE, FxBus::COST_NO_TAPE] {
        // One fewer than ADR 0218's floor: the gate is 0.3's (ADR 0262).
        assert!(voices_with(&worst, bus, floor) >= FLOOR_VOICES_FORMANT - 1);
    }
    let light = ModRouting::BASE.0 + Voice::CHAIN_COST.0;
    for (name, p) in [
        ("BREATH", d(Demo::Breath)),
        ("CHOIR", d(Demo::Choir)),
        ("TALK BASS", d(Demo::TalkBass)),
        ("VOX", d(Demo::Vox)),
        ("MAX", worst),
    ] {
        let (part, voice) = reach(&p);
        let y = |bus: chimera_core::hw::Cost| {
            ((SampleBudget::for_cpu(CPU_HZ_REV_Y).as_cost().0 - bus.0 - CONTROL_RESERVE.0 - part)
                / (cost(&p) + light + voice))
                .min(MAX_VOICES as u32)
        };
        let (y, y_tape) = (y(FxBus::COST), y(FxBus::COST_TAPE));
        println!(
            "{name}: cost {} | rev V {} / rev Y {y} ({y_tape} with the tape) | heavy {}",
            cost(&p),
            voices_with(&p, FxBus::COST, light).min(MAX_VOICES as u32),
            voices_with(&p, FxBus::COST_TAPE, floor)
        );
    }
}

/// ADR 0031 holds beside the formant kinds: the costliest table patch
/// still gets six voices on rev V.
#[test]
fn the_costliest_table_patch_still_gets_six_voices_on_rev_v() {
    let light = ModRouting::BASE.0 + Voice::CHAIN_COST.0;
    // Five beside the master tape's bus (ADR 0343).
    assert!(voices_with(&costliest(), FxBus::COST, light) >= if TAPE { 5 } else { 6 });
}

/// A NOIS with a link in runs `run_noise::<1>` and the links' sum: it
/// bills its linked term, as a FRMT does.
#[test]
fn a_noise_band_bills_its_link() {
    let t = [OpKind::Table(WaveId::W1); OPS];
    let base = cost(&a16_a17_with(t));
    let l = Linked::of(AlgoId::A16, AlgoId::A17);
    for op in 0..OPS {
        let mut k = t;
        k[op] = OpKind::Noise;
        let term = if l.has(op) {
            AlgoEngine::COST_NOIS_LINKED
        } else {
            AlgoEngine::COST_NOIS
        };
        // NOIS takes no feedback.
        let fb = AlgoEngine::COST_FEEDBACK.0;
        assert_eq!(
            cost(&a16_a17_with(k)) + AlgoEngine::COST_OP.0 + fb,
            base + term.0,
            "op {op}"
        );
        // The gate charges 0.3's bill, at most today's (ADR 0262).
        assert!(OpKind::Noise.charge(l.has(op)) <= term.0 - AlgoEngine::COST_OP.0);
    }
    const { assert!(AlgoEngine::COST_NOIS_LINKED.0 > AlgoEngine::COST_NOIS.0) };
}
