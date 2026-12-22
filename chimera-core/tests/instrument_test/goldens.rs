// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A performance-level render for the new goldens: `blocks` blocks, notes
/// on at block 0 and off at `blocks / 2`, every DAC sample hashed.
fn render_perf(perf: &Performance, notes: &[(u8, u8)], blocks: usize) -> Vec<f32> {
    render_tap(perf, notes, blocks, |rig| rig.out())
}

/// `render_perf`, each block read from `tap` after `render`.
fn render_tap(
    perf: &Performance,
    notes: &[(u8, u8)],
    blocks: usize,
    tap: fn(&Rig) -> &DacOut,
) -> Vec<f32> {
    let shared = AudioShared::from_performance(perf);
    let mut rig = Rig::new();
    let mut all = Vec::new();
    for b in 0..blocks {
        for &(ch, n) in notes {
            if b == 0 {
                rig.inst.handle(on(ch, n), &shared);
            }
            if b == blocks / 2 {
                rig.inst.handle(off(ch, n), &shared);
            }
        }
        rig.block(&shared);
        for pair in tap(&rig) {
            all.extend_from_slice(pair);
        }
    }
    all
}

const CHORD4: [(u8, u8); 4] = [(0, 60), (0, 64), (0, 67), (0, 71)];

fn chord() -> Vec<f32> {
    render_perf(&Performance::new(), &CHORD4, 200)
}

/// Part 2 plays Modal out of pair 2.
fn two_parts() -> Vec<f32> {
    render_perf(&two_parts_perf(), &[(0, 60), (1, 67)], 200)
}

fn two_parts_perf() -> Performance {
    let mut perf = Performance::new();
    **perf.edit(PartId::ALL[1]).sound = Sound::init(EngineType::Modal);
    perf.edit(PartId::ALL[1]).mix.output = DacPair::P2;
    perf.edit(PartId::ALL[1]).mix.pan = 0.5;
    perf
}

/// Part 1 on a lone sine: the reverb scenes lock the FX, not INIT's
/// voicing (INIT through this reverb peaks at 1.55: private #193).
fn sine_perf() -> Performance {
    let mut perf = Performance::new();
    *perf
        .edit(PartId::ALL[0])
        .sound
        .params
        .algo_mut()
        .expect("an ALGO Sound") = AlgoParams::single(WaveId::W1);
    perf
}

fn reverb_send(send: f32) -> Vec<f32> {
    render_perf(&reverb_perf(send), &[(0, 60)], 300)
}

fn reverb_perf(send: f32) -> Performance {
    let mut perf = sine_perf();
    perf.fx.reverb.mix = 0.5;
    perf.fx.reverb.time = 0.7;
    perf.edit(PartId::ALL[0]).sound.params.out.sends[2] = SendLevel::new(send);
    perf
}

/// ADR 0011's gate for `reverb_send_on`: finite, within ±1.0, and the
/// reverb audible over the dry render.
#[test]
fn reverb_send_on_passes_the_sanity_gate() {
    let (dry, wet) = (reverb_send(0.0), reverb_send(0.5));
    assert!(wet.iter().all(|s| s.is_finite()));
    assert!(peak(&wet) <= 1.0, "{}", peak(&wet));
    let diff: Vec<f32> = wet.iter().zip(&dry).map(|(a, b)| a - b).collect();
    assert!(peak(&diff) > 1e-3);
}

/// Six voices of the factory SAW LEAD, which fits six (ADR 0026).
fn six_voice_chord() -> Vec<f32> {
    render_perf(&factory(4), &CHORD6.map(|n| (0, n)), 200)
}

#[test]
fn a_six_voice_saw_lead_chord_is_not_refused() {
    let shared = AudioShared::from_performance(&factory(4));
    let mut rig = Rig::new();
    for n in CHORD6 {
        rig.inst.handle(on(0, n), &shared);
    }
    rig.block(&shared);
    let a = rig.inst.allocator();
    assert_eq!(a.refused(), 0);
    assert_eq!(a.slots().iter().filter(|s| !s.is_free()).count(), 6);
}

/// ADR 0026: TX EPIANO fits five voices, so the sixth note steals the
/// oldest held one (voice_alloc rule 4) and the pool stays in budget.
#[test]
fn a_six_note_tx_epiano_chord_stays_in_budget() {
    let shared = AudioShared::from_performance(&factory(1));
    let mut rig = Rig::new();
    for n in CHORD6 {
        rig.inst.handle(on(0, n), &shared);
        assert!(rig.inst.allocator().sounding_cost() + FxBus::COST <= BUDGET.as_cost());
    }
    for _ in 0..4 {
        rig.block(&shared);
    }
    let a = rig.inst.allocator();
    assert!(a.sounding_cost() + FxBus::COST <= BUDGET.as_cost());
    assert_eq!(a.refused(), 0);
    let mut held: Vec<u8> = a
        .slots()
        .iter()
        .filter_map(|s| s.note().filter(|_| s.held()).map(|n| n.get()))
        .collect();
    held.sort();
    assert_eq!(held, CHORD6[1..], "the oldest note, 48, was stolen");
}

#[test]
fn the_test_budget_keeps_the_pre_diet_voice_share() {
    assert_eq!(
        BUDGET.as_cost().0,
        FxBus::COST.0
            + Knobs::RESERVE.0
            + LfoClock::RESERVE.0
            + chimera_core::budget::PART_REST.0
            + VOICE_SHARE
    );
}

/// ADR 0040: on rev V a light patch (SAW LEAD, 555) plays every voice the
/// budget allows, ten of the pool's twelve (ADR 0341; eight, the whole old
/// pool, before).
#[test]
fn a_light_patch_plays_every_voice_on_rev_v() {
    let shared = AudioShared::from_performance(&factory(4));
    let mut rig = Rig::rev_v();
    for n in CHORD_FULL {
        rig.inst.handle(on(0, n), &shared);
    }
    rig.block(&shared);
    let a = rig.inst.allocator();
    assert_eq!(a.refused(), 0);
    assert_eq!(a.slots().iter().filter(|s| !s.is_free()).count(), 10);
    assert!(a.sounding_cost() + FxBus::COST <= SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost());
}

/// ADR 0341: all twelve voices play on a budget that holds them, none
/// refused, and a thirteenth note steals the oldest.
#[test]
fn twelve_voices_play_and_a_thirteenth_steals_the_oldest() {
    let shared = AudioShared::from_performance(&factory(4));
    super::whole_bills();
    let mut rig = Rig::with_budget(SampleBudget::for_cpu(u32::MAX));
    for n in CHORD_FULL {
        rig.inst.handle(on(0, n), &shared);
    }
    rig.block(&shared);
    let sounding = |rig: &Rig| {
        let slots = rig.inst.allocator().slots();
        (
            slots.iter().filter(|s| !s.is_free()).count(),
            rig.inst.sounding(),
        )
    };
    assert_eq!(rig.inst.allocator().refused(), 0);
    assert_eq!(sounding(&rig).0, 12);
    assert_eq!(rig.inst.sounding(), 12);
    rig.inst.handle(on(0, 100), &shared);
    rig.block(&shared);
    let slots = rig.inst.allocator().slots();
    assert_eq!(sounding(&rig).0, 12);
    assert_eq!(rig.inst.allocator().refused(), 0);
    assert!(
        slots
            .iter()
            .all(|s| s.note() != MidiNote::new(CHORD_FULL[0]))
    );
    assert!(slots.iter().any(|s| s.note() == MidiNote::new(100)));
}

/// Spec "Done when" and ADR 0040: on rev V the allocator grants the
/// costliest patch, A16 ∪ A17, six voices: a full-pool chord steals, so six
/// of its notes sound and none is refused.
#[test]
fn the_costliest_patch_plays_six_voices_on_rev_v() {
    use chimera_core::dsp::algo::algorithms::AlgoId;
    let mut shared = AudioShared::default();
    let a = shared.parts[0].params.algo_mut().expect("an ALGO Sound");
    a.try_set_algs(AlgoId::A16, AlgoId::A17).unwrap();
    a.morph = 64;
    for op in a.ops.iter_mut() {
        (op.level, op.feedback) = (99, chimera_core::dsp::algo::params::Fdbk::tx(7));
    }
    let mut rig = Rig::rev_v();
    for n in CHORD_FULL {
        rig.inst.handle(on(0, n), &shared);
    }
    rig.block(&shared);
    let a = rig.inst.allocator();
    assert_eq!(a.refused(), 0);
    // Five with the master tape's bus (ADR 0343).
    let costliest = if cfg!(feature = "master-tape") { 5 } else { 6 };
    assert_eq!(a.slots().iter().filter(|s| !s.is_free()).count(), costliest);
    assert!(a.sounding_cost() + FxBus::COST <= SampleBudget::for_cpu(CPU_HZ_REV_V).as_cost());
}

/// Recorded when the instrument path landed (plan Task 12). Re-record only
/// for an intended sound change (`common::golden`). Every row re-recorded
/// at Task 17 for ADR 0060's voice DC blocker; each comment names what came
/// before. The Algo rows re-recorded for the filter's C1 `saturate` (ADR
/// 0063), then every row for its INIT (OUT LEVEL 45/128, RR 5), then
/// every row for CLEAN's ACCURATE tan and exact divides (private #57), and
/// `two_parts_two_pairs` (P2 is Modal INIT, STRING) for STRING's out_gain 5.7;
/// then every row for CLEAN's k law and trims (ADR 0096).
const GOLDENS: &[(&str, u64)] = &[
    ("poly_chord", 0xb9544bfa7167d541), // ADR 0049 INIT, then the ADR 0050 output trim
    // Re-recorded: Modal 2 step A, then ADR 0058's gain, then Task 18's DAMP make-up,
    // then the free ring on release (ADR 0062).
    ("two_parts_two_pairs", 0x7e10d802c9627660),
    ("reverb_send_off", 0x94afe72821ee8659), // ADR 0049 INIT, then the ADR 0050 output trim
    ("reverb_send_on", 0x5866b59e47ace407), // ADR 0049 INIT, the ADR 0050 output trim, then ADR 0278 send taper
    ("six_voice_chord", 0x38adad839982e05d), // ADR 0049 INIT, then the ADR 0050 output trim
                                            // Every row re-recorded for ADR 0109's master gain and soft knee.
];

/// ADR 0050: everything before the limiter is the mix unchanged by it,
/// bit for bit. These are the goldens as ADR 0049's INIT recorded them,
/// before the output trim; every row re-recorded for ADR 0060's voice DC
/// blocker, for ADR 0063's C1 `saturate` and INIT, and for CLEAN's
/// ACCURATE tan and exact divides (private #57); `two_parts_two_pairs` for
/// STRING's out_gain 5.7; every row for CLEAN's k law and trims (ADR 0096).
const PRE_LIMITER: &[(&str, u64)] = &[
    ("poly_chord", 0xa98347004dd98bd1),
    // Re-recorded: Modal 2 step A's resonators (spec § Tests), then ADR 0058's gain,
    // then Task 18's DAMP make-up,
    // then the free ring on release (ADR 0062).
    ("two_parts_two_pairs", 0xd99624a73d54cb08),
    ("reverb_send_off", 0xcc51ca4880bc456d),
    ("reverb_send_on", 0xd0030dead617f520), // ADR 0278 send taper
    ("six_voice_chord", 0x5132735055c0c78d),
];

/// A named golden case: a case name paired with its render function.
type GoldenCase = (&'static str, fn() -> Vec<f32>);

#[test]
fn instrument_goldens_match() {
    let cases: [GoldenCase; 5] = [
        ("poly_chord", chord),
        ("two_parts_two_pairs", two_parts),
        ("reverb_send_off", || reverb_send(0.0)),
        ("reverb_send_on", || reverb_send(0.5)),
        ("six_voice_chord", six_voice_chord),
    ];
    let got: Vec<_> = cases
        .into_iter()
        .map(|(name, render)| (name, fnv1a(&render())))
        .collect();
    common::golden::check(GOLDENS, &got);
}

#[test]
fn the_mix_before_the_limiter_is_mains() {
    fn pre(rig: &Rig) -> &DacOut {
        rig.dac.input()
    }
    let cases: [(&str, Vec<f32>); 5] = [
        (
            "poly_chord",
            render_tap(&Performance::new(), &CHORD4, 200, pre),
        ),
        (
            "two_parts_two_pairs",
            render_tap(&two_parts_perf(), &[(0, 60), (1, 67)], 200, pre),
        ),
        (
            "reverb_send_off",
            render_tap(&reverb_perf(0.0), &[(0, 60)], 300, pre),
        ),
        (
            "reverb_send_on",
            render_tap(&reverb_perf(0.5), &[(0, 60)], 300, pre),
        ),
        (
            "six_voice_chord",
            render_tap(&factory(4), &CHORD6.map(|n| (0, n)), 200, pre),
        ),
    ];
    let got: Vec<_> = cases.iter().map(|(name, v)| (*name, fnv1a(v))).collect();
    let failures = common::golden::mismatches(PRE_LIMITER, &got);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// What the goldens lock is what the spec asks for.
#[test]
fn golden_scenes_do_what_they_say() {
    let frames = |v: &[f32], pair: usize| -> Vec<f32> {
        v.chunks(BLOCK_SIZE * 2 * DAC_PAIRS)
            .flat_map(|b| b[pair * BLOCK_SIZE * 2..][..BLOCK_SIZE * 2].to_vec())
            .collect()
    };
    // Four voices sound at once.
    let single = render_perf(&Performance::new(), &[(0, 60)], 200);
    assert!(peak(&chord()) > peak(&single));
    // Part 2 plays out of pair 2 only; pair 3 stays silent.
    let two = two_parts();
    assert!(peak(&frames(&two, 1)) > 0.01);
    assert_eq!(peak(&frames(&two, 2)), 0.0);
    // The send adds a reverb return (to pair 1) and nothing else changes
    // when it is 0: send off = no FX at all.
    let (dry, wet) = (reverb_send(0.0), reverb_send(0.5));
    assert_ne!(fnv1a(&dry), fnv1a(&wet));
    assert_eq!(
        fnv1a(&dry),
        fnv1a(&render_perf(&sine_perf(), &[(0, 60)], 300))
    );
}

/// Review Focus: a Part's channel changes while a key is held. The
/// note-off arrives on the channel the note-on came from and still
/// releases the voice (no stuck note).
#[test]
fn note_off_follows_the_note_on_channel() {
    let mut rig = Rig::new();
    let mut shared = AudioShared::default();
    rig.inst.handle(on(0, 60), &shared);
    rig.block(&shared);
    shared.parts[0].mix.channel = MidiChannel::new(3).unwrap();
    rig.inst.handle(off(0, 60), &shared);
    assert!(!rig.inst.allocator().slots()[0].held());
}
