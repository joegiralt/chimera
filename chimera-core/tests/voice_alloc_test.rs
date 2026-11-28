// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Digitone-style voice allocation (instrument-core spec § Voice allocation).

use chimera_core::MidiNote;
use chimera_core::hw::{
    AUDIO_BUDGET_PERCENT, BASE_VOICES, CPU_HZ_REV_V, Cost, MAX_VOICES, SampleBudget,
};
use chimera_core::part::PartMode::{self, Mono, Poly};
use chimera_core::project::PartId;
use chimera_core::voice_alloc::{Alloc, Allocator, Place};

/// The 7,000 cycles a sample these scenarios' bills were written against,
/// whatever share of the chip audio gets.
const BUDGET: SampleBudget =
    SampleBudget::for_cpu((7_000 * 4_800_000 / AUDIO_BUDGET_PERCENT as u64) as u32);
/// Room for the whole pool of `NOTE_COST` voices (12 x 610 = 7,320), for the
/// scenarios about the pool, not the budget.
const POOL_BUDGET: SampleBudget =
    SampleBudget::for_cpu((8_000 * 4_800_000 / AUDIO_BUDGET_PERCENT as u64) as u32);
const NOTE_COST: Cost = Cost(610);
const NONE: Cost = Cost::ZERO;

fn n(v: u8) -> MidiNote {
    MidiNote::new(v).unwrap()
}

fn on(a: &mut Allocator, part: u8, mode: PartMode, note: u8) -> Alloc {
    a.note_on(
        PartId::ALL[usize::from(part)],
        mode,
        n(note),
        NOTE_COST,
        NONE,
    )
}

fn voice(r: Alloc) -> usize {
    match r {
        Alloc::Voice(v) => v.index(),
        Alloc::Refused => panic!("refused"),
    }
}

#[test]
fn poly_takes_free_voices_round_robin() {
    let mut a = Allocator::new(POOL_BUDGET);
    let got: Vec<usize> = (0..3).map(|i| voice(on(&mut a, 0, Poly, 60 + i))).collect();
    assert_eq!(got, [0, 1, 2]);
    a.release(VoiceIdx::ALL[0]);
    a.release_finished(VoiceIdx::ALL[0]);
    // The next notes continue after the last voice used, wrapping round the
    // first eight, instead of reusing the just-freed voice 0, and only
    // then (none of the eight free) take the voices past them (ADR 0341).
    let got: Vec<usize> = (0..MAX_VOICES as u8 - 2)
        .map(|i| voice(on(&mut a, 0, Poly, 70 + i)))
        .collect();
    let want: Vec<usize> = (3..BASE_VOICES)
        .chain([0])
        .chain(BASE_VOICES..MAX_VOICES)
        .collect();
    assert_eq!(got, want);
}

/// A passage the old pool of eight held plays on the same voices: the ones
/// past the eighth are only for what the first eight cannot hold.
#[test]
fn the_first_eight_voices_are_taken_before_the_rest() {
    let mut a = Allocator::new(POOL_BUDGET);
    let mut busy: Vec<(usize, u8)> = Vec::new();
    let mut next_note = 0u8;
    // A seeded walk of at most eight notes sounding at once: every voice
    // picked is one of the first eight, round-robin as the old pool was.
    let mut rr = 0usize;
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    for step in 0..2_000u32 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        if busy.len() == BASE_VOICES || (busy.len() > 2 && x.is_multiple_of(3)) {
            let at = (x >> 8) as usize % busy.len();
            let (v, _) = busy.swap_remove(at);
            a.release(VoiceIdx::ALL[v]);
            a.release_finished(VoiceIdx::ALL[v]);
            continue;
        }
        // A key none sounds: a re-strike takes its own voice (rule 2).
        let note = loop {
            next_note = (next_note + 1) % 80;
            if !busy.iter().any(|b| b.1 == 30 + next_note) {
                break 30 + next_note;
            }
        };
        let v = voice(on(&mut a, 0, Poly, note));
        let want = (0..BASE_VOICES)
            .map(|i| (rr + i) % BASE_VOICES)
            .find(|w| !busy.iter().any(|b| b.0 == *w))
            .unwrap();
        assert_eq!(v, want, "step {step}");
        rr = (v + 1) % BASE_VOICES;
        busy.push((v, note));
    }
}

/// A streamed note's pick is held to the voices that have rings (ADR
/// 0341): with the first eight busy it steals the oldest of them rather
/// than take a free voice past them, which an unrestricted pick takes.
#[test]
fn a_pick_within_the_streaming_voices_never_leaves_them() {
    use chimera_core::hw::STREAM_VOICES;
    let mut a = Allocator::new(POOL_BUDGET);
    for i in 0..STREAM_VOICES as u8 {
        on(&mut a, 0, Poly, 40 + i);
    }
    let pick = |a: &Allocator, within: VoiceSet| {
        a.pick_where(
            PartId::ALL[1],
            Poly,
            n(90),
            (NOTE_COST, NONE),
            &|_| true,
            Place {
                within,
                ..Place::ANY
            },
        )
        .map(VoiceIdx::index)
    };
    assert_eq!(pick(&a, VoiceSet::ALL), Some(STREAM_VOICES), "a free one");
    assert_eq!(pick(&a, VoiceSet::STREAMING), Some(0), "the oldest");
    // However the pool fills, a streaming pick stays among the first eight.
    for i in 0..4u8 {
        on(&mut a, 0, Poly, 60 + i);
        let v = pick(&a, VoiceSet::STREAMING).unwrap();
        assert!(v < STREAM_VOICES, "voice {v}");
    }
}

/// While a source streams a plain note takes the voices past the first
/// eight first (`Place::high_first`), keeping 0 to 7 free for streams, and
/// only then the first eight; the free voices 8 to 11 are used before a
/// steal either way.
#[test]
fn a_plain_note_beside_a_stream_takes_the_high_voices_first() {
    let mut a = Allocator::new(POOL_BUDGET);
    let high = Place {
        high_first: true,
        ..Place::ANY
    };
    let mut got = Vec::new();
    for i in 0..MAX_VOICES as u8 {
        let v = a
            .pick_where(
                PartId::ALL[0],
                Poly,
                n(40 + i),
                (NOTE_COST, NONE),
                &|_| true,
                high,
            )
            .unwrap();
        a.book(v, PartId::ALL[0], Poly, n(40 + i), NOTE_COST);
        got.push(v.index());
    }
    assert_eq!(got, [8, 9, 10, 11, 0, 1, 2, 3, 4, 5, 6, 7]);
}

/// A DRUM hit beside a stream takes 8 to 11 first too (`pick_hit_at`).
#[test]
fn a_hit_beside_a_stream_takes_the_high_voices_first() {
    let a = Allocator::new(POOL_BUDGET);
    let hit = |high| {
        a.pick_hit_at(
            PartId::ALL[0],
            Poly,
            n(0),
            (NOTE_COST, NONE),
            (Steal::Any, high),
        )
        .map(VoiceIdx::index)
    };
    assert_eq!(hit(false), Some(0));
    assert_eq!(hit(true), Some(8));
}

/// All twelve voices play and then the oldest is stolen, round the whole
/// pool.
#[test]
fn twelve_voices_play_and_the_thirteenth_steals_the_oldest() {
    let mut a = Allocator::new(POOL_BUDGET);
    let got: Vec<usize> = (0..MAX_VOICES as u8)
        .map(|i| voice(on(&mut a, 0, Poly, 40 + i)))
        .collect();
    assert_eq!(got, (0..MAX_VOICES).collect::<Vec<_>>());
    assert_eq!(a.slots().iter().filter(|s| !s.is_free()).count(), 12);
    assert_eq!(voice(on(&mut a, 1, Poly, 90)), 0, "the oldest");
    assert_eq!(voice(on(&mut a, 1, Poly, 91)), 1, "then the next");
}

#[test]
fn full_pool_steals_the_oldest_voice_across_parts() {
    let mut a = Allocator::new(POOL_BUDGET);
    for i in 0..MAX_VOICES as u8 {
        on(&mut a, i % 2, Poly, 60 + i); // parts 0 and 1 interleaved
    }
    let v = voice(on(&mut a, 2, Poly, 90)); // part 2, pool full
    assert_eq!(v, 0, "voice 0 (part 0, note 60) is the oldest");
    assert_eq!(
        (a.slots()[0].part(), a.slots()[0].note()),
        (Some(PartId::ALL[2]), Some(n(90)))
    );
}

#[test]
fn mono_voices_are_never_stolen() {
    let mut a = Allocator::new(BUDGET);
    let mono = voice(on(&mut a, 0, Mono, 40)); // oldest voice, but mono
    for i in 1..MAX_VOICES as u8 {
        on(&mut a, 1, Poly, 60 + i);
    }
    let stolen = voice(on(&mut a, 2, Poly, 90));
    assert_ne!(stolen, mono);
    assert_eq!(a.slots()[mono].note(), Some(n(40)));
}

#[test]
fn refuses_when_every_voice_is_mono() {
    // Six Parts' mono voices fill the budget (not the pool: a Part has one
    // mono voice, and there are six Parts): the Poly note would have to
    // steal, and mono voices are never stolen.
    let mut a = Allocator::new(BUDGET);
    for p in PartId::ALL {
        let _ = a.note_on(p, Mono, n(60), Cost(1_150), NONE);
    }
    assert_eq!(a.slots().iter().filter(|s| !s.is_free()).count(), 6);
    assert_eq!(on(&mut a, 0, Poly, 61), Alloc::Refused);
    assert_eq!(a.refused(), 1);
}

#[test]
fn mono_retrigger_reuses_its_voice() {
    let mut a = Allocator::new(BUDGET);
    let v = voice(on(&mut a, 3, Mono, 60));
    assert_eq!(voice(on(&mut a, 3, Mono, 64)), v);
    assert_eq!(a.slots()[v].note(), Some(n(64)));
    assert_eq!(
        a.slots()
            .iter()
            .filter(|s| s.part() == Some(PartId::ALL[3]))
            .count(),
        1
    );
    assert!(a.slots()[v].held());
}

/// `release` un-holds exactly the voice named; releasing twice, a free
/// voice or an out-of-range index is a no-op.
#[test]
fn release_unholds_only_that_voice() {
    let mut a = Allocator::new(BUDGET);
    let v0 = voice(on(&mut a, 0, Poly, 60));
    let v1 = voice(on(&mut a, 1, Poly, 60)); // same note, other part
    a.release(VoiceIdx::ALL[v1]);
    assert!(a.slots()[v0].held());
    assert!(!a.slots()[v1].held());
    a.release(VoiceIdx::ALL[v1]); // already released
    a.release(VoiceIdx::ALL[5]); // free
    assert_eq!(
        a.slots()[v1].part(),
        Some(PartId::ALL[1]),
        "released, tail still rings"
    );
    assert!(a.slots()[5].is_free() && a.slots()[v0].held());
}

/// Rule 5: a released voice keeps its slot (its tail rings) until the
/// engine reports inactive; a held voice is never freed that way.
#[test]
fn tails_keep_the_voice_until_finished() {
    let mut a = Allocator::new(BUDGET);
    let v = voice(on(&mut a, 0, Poly, 60));
    a.release_finished(VoiceIdx::ALL[v]); // still held: ignored
    assert_eq!(a.slots()[v].part(), Some(PartId::ALL[0]));
    a.release(VoiceIdx::ALL[v]);
    assert_eq!(a.slots()[v].part(), Some(PartId::ALL[0]), "tail rings");
    a.release_finished(VoiceIdx::ALL[v]);
    assert!(a.slots()[v].is_free());
}

/// Rule 4: over budget, steal one voice if that makes room, else refuse
/// without stealing.
#[test]
fn cpu_budget_steals_or_refuses() {
    let modal = Cost(1_210);
    let mut a = Allocator::new(BUDGET);
    let fx = Cost(1_000);
    // 4 Modal voices + FX = 5,840; a 5th would be 7,050 > 7,000.
    for i in 0..4 {
        assert!(matches!(
            a.note_on(PartId::ALL[0], Poly, n(60 + i), modal, fx),
            Alloc::Voice(_)
        ));
    }
    assert_eq!(
        a.note_on(PartId::ALL[1], Poly, n(70), modal, fx),
        Alloc::Voice(VoiceIdx::ALL[0]),
        "steals the oldest"
    );
    assert_eq!(a.sounding_cost(), Cost(4 * 1_210));
    // Nothing to steal that frees enough: a voice costing more than the
    // whole budget is refused and nothing is stolen.
    let before: Vec<_> = a.slots().iter().map(|s| (s.part(), s.note())).collect();
    assert_eq!(
        a.note_on(PartId::ALL[2], Poly, n(80), Cost(6_500), fx),
        Alloc::Refused
    );
    let after: Vec<_> = a.slots().iter().map(|s| (s.part(), s.note())).collect();
    assert_eq!(before, after);
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Seeded property test: random notes on/off across parts and modes.
/// Steals take a released tail before a held note and never a mono voice.
#[test]
fn random_play_keeps_the_pool_invariants() {
    const COSTS: [Cost; 3] = [Cost(610), Cost(710), Cost(1_210)];
    const FX: Cost = Cost(1_000);
    let (mut refusals, mut steals) = (0u32, 0u32);
    for seed in 1..=20u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let modes: [PartMode; 6] =
            core::array::from_fn(|_| if rng.below(3) == 0 { Mono } else { Poly });
        let mut a = Allocator::new(BUDGET);
        // Model: every held (part, note) and the voice playing it.
        let mut held: Vec<(u8, u8, usize)> = Vec::new();
        for step in 0..2_000 {
            let part = rng.below(6) as u8;
            let note = 48 + rng.below(12) as u8;
            let ctx = format!("seed {seed} step {step}");
            match rng.below(4) {
                0 | 1 => {
                    if held.iter().any(|h| h.0 == part && h.1 == note) {
                        continue;
                    }
                    let before: Vec<_> = a
                        .slots()
                        .iter()
                        .map(|s| (s.part(), s.note(), s.held()))
                        .collect();
                    let cost = COSTS[part as usize % 3];
                    if let Alloc::Voice(v) = a.note_on(
                        PartId::ALL[part as usize],
                        modes[part as usize],
                        n(note),
                        cost,
                        FX,
                    ) {
                        // The voice's previous held note, if any, was stolen or
                        // (same mono part) retriggered: it is no longer held.
                        let v = v.index();
                        held.retain(|h| h.2 != v);
                        held.push((part, note, v));
                        if let (Some(p), _, was_held) = before[v] {
                            let p = p.index() as u8;
                            assert!(
                                modes[p as usize] == Poly || p == part,
                                "{ctx}: mono voice of part {p} stolen"
                            );
                            let stolen = p != part || modes[p as usize] == Poly;
                            steals += stolen as u32;
                            // Tails go first: a held voice is stolen only
                            // when no non-mono voice was ringing out.
                            let tail_ringing = before.iter().any(|&(q, _, h)| {
                                q.is_some_and(|q| modes[q.index()] == Poly) && !h
                            });
                            assert!(
                                !(stolen && was_held && tail_ringing),
                                "{ctx}: held voice stolen over a tail"
                            );
                        }
                    }
                }
                2 => {
                    if let Some(i) = held.iter().position(|h| h.0 == part && h.1 == note) {
                        let (_, _, v) = held.remove(i);
                        a.release(VoiceIdx::ALL[v]);
                    }
                }
                _ => {
                    let v = rng.below(MAX_VOICES as u64) as usize;
                    a.release_finished(VoiceIdx::ALL[v]); // the engine went quiet
                }
            }
            // Every held note is still on its voice, held; nothing else is held.
            for &(p, nn, v) in &held {
                let s = &a.slots()[v];
                assert_eq!(
                    (s.part(), s.note(), s.held()),
                    (Some(PartId::ALL[p as usize]), Some(n(nn)), true),
                    "{ctx}"
                );
            }
            assert_eq!(
                a.slots().iter().filter(|s| s.held()).count(),
                held.len(),
                "{ctx}"
            );
            // A mono part plays at most one voice.
            for p in 0..6u8 {
                if modes[p as usize] == Mono {
                    assert!(
                        a.slots()
                            .iter()
                            .filter(|s| s.part() == Some(PartId::ALL[p as usize]))
                            .count()
                            <= 1,
                        "{ctx}"
                    );
                }
            }
            // The sounding total never exceeds the budget.
            assert!(a.sounding_cost() + FX <= BUDGET.as_cost(), "{ctx}");
        }
        refusals += a.refused();
    }
    // The random play reached both the steal and the refuse paths.
    assert!(
        steals > 0 && refusals > 0,
        "steals {steals}, refusals {refusals}"
    );
}

/// A Sound change re-costs its sounding voices; over the budget, the newest
/// held voice is shed (ADR 0027): marked dying, still counted, freed when
/// its fade ends.
#[test]
fn recost_sheds_the_newest_held_voice_over_budget() {
    let mut a = Allocator::new(BUDGET);
    let fx = Cost(600);
    for i in 0..6 {
        on(&mut a, 0, Poly, 60 + i); // 6 × 610 + 600 = 4,260
    }
    for v in 0..6 {
        a.recost(VoiceIdx::ALL[v], Cost(1_210)); // the part switched to Modal: 7,860
    }
    let mut shed = Vec::new();
    while let Some(v) = a.shed(fx).map(VoiceIdx::index) {
        shed.push(v);
    }
    assert_eq!(shed, [5], "newest first, only as many as needed");
    assert!(a.slots()[5].dying() && !a.slots()[5].is_free());
    assert_eq!(a.sounding_cost() + fx, Cost(6 * 1_210 + 600));
    a.release_finished(VoiceIdx::ALL[5]); // the fade ended
    assert!(a.slots()[5].is_free());
    assert!(a.sounding_cost() + fx <= BUDGET.as_cost());
}

/// ADR 0027: a recost over budget takes the oldest tail before any held note.
#[test]
fn recost_sheds_a_tail_before_a_held_note() {
    let mut a = Allocator::new(BUDGET);
    let fx = Cost(600);
    for i in 0..6 {
        on(&mut a, 0, Poly, 60 + i);
    }
    a.release(VoiceIdx::ALL[3]);
    a.release(VoiceIdx::ALL[1]);
    for v in 0..6 {
        a.recost(VoiceIdx::ALL[v], Cost(1_210));
    }
    assert_eq!(a.shed(fx).map(VoiceIdx::index), Some(1), "the oldest tail");
    assert_eq!(a.shed(fx).map(VoiceIdx::index), None);
}

/// A dying voice is neither stolen, retriggered nor shed again before its
/// fade ends. A note-on takes it only when no voice is free.
#[test]
fn a_dying_voice_keeps_its_slot_until_freed() {
    let mut a = Allocator::new(POOL_BUDGET);
    let fx = Cost(600);
    for i in 0..MAX_VOICES as u8 {
        on(&mut a, 0, Poly, 60 + i);
    }
    a.release(VoiceIdx::ALL[2]);
    for v in 0..MAX_VOICES {
        a.recost(VoiceIdx::ALL[v], Cost(1_210));
    }
    assert_eq!(a.shed(fx).map(VoiceIdx::index), Some(2));
    // More over budget: the next shed takes another voice, never 2.
    let mut shed = vec![2];
    for v in 0..MAX_VOICES {
        a.recost(VoiceIdx::ALL[v], Cost(1_500));
    }
    while let Some(v) = a.shed(fx).map(VoiceIdx::index) {
        assert_ne!(v, 2, "shed twice");
        shed.push(v);
    }
    for v in 0..MAX_VOICES {
        a.recost(VoiceIdx::ALL[v], Cost(100)); // room again
    }
    let live = (0..MAX_VOICES).find(|v| !shed.contains(v)).unwrap();
    a.release(VoiceIdx::ALL[live]);
    a.release_finished(VoiceIdx::ALL[live]);
    assert_eq!(voice(on(&mut a, 1, Poly, 80)), live, "a free voice first");
    assert!(a.slots()[2].dying());
    assert_eq!(a.slots()[2].note(), Some(n(62)));
    let v = voice(on(&mut a, 1, Poly, 81));
    assert!(shed.contains(&v), "then a dying one, not a held note");
    assert!(!a.slots()[v].dying() && a.slots()[v].held());
    a.release_finished(VoiceIdx::ALL[v]); // the old note's fade ended: the new one stays
    assert_eq!(a.slots()[v].note(), Some(n(81)));
    for &d in shed.iter().filter(|&&d| d != v) {
        a.release_finished(VoiceIdx::ALL[d]);
        assert!(a.slots()[d].is_free());
    }
}

/// private #33 M7: a dying voice's cost does not count against a note-on, so over
/// budget only by the dying voice, the note takes a free slot and steals
/// nothing.
#[test]
fn a_note_on_does_not_pay_for_a_dying_voice() {
    let mut a = Allocator::new(BUDGET);
    let fx = Cost(600);
    for i in 0..5 {
        on(&mut a, 0, Poly, 60 + i);
    }
    for v in 0..5 {
        a.recost(VoiceIdx::ALL[v], Cost(1_400)); // 7,600: one must go
    }
    assert_eq!(a.shed(fx).map(VoiceIdx::index), Some(4));
    let v = voice(a.note_on(PartId::ALL[1], Poly, n(80), Cost(600), fx));
    assert_eq!(v, 5, "a free voice");
    assert!((0..4).all(|v| a.slots()[v].held() && a.slots()[v].note() == Some(n(60 + v as u8))));
    assert!(a.slots()[4].dying());
}

/// A Mono part whose voice is dying takes another voice, not the dying one.
#[test]
fn a_mono_part_does_not_retrigger_its_dying_voice() {
    let mut a = Allocator::new(BUDGET);
    let m = voice(on(&mut a, 0, Mono, 60));
    a.recost(VoiceIdx::ALL[m], Cost(7_001));
    assert_eq!(a.shed(NONE).map(VoiceIdx::index), Some(m));
    a.recost(VoiceIdx::ALL[m], Cost(100));
    let v = voice(on(&mut a, 0, Mono, 62));
    assert_ne!(v, m);
    assert!(a.slots()[m].dying());
}

/// Review Focus: a Part switched from Poly to Mono while a chord is held
/// still releases the chord (no stuck notes); new notes share one voice.
#[test]
fn poly_to_mono_switch_releases_the_held_chord() {
    let mut a = Allocator::new(BUDGET);
    let chord: Vec<usize> = (0..3).map(|i| voice(on(&mut a, 0, Poly, 60 + i))).collect();
    let m = voice(on(&mut a, 0, Mono, 72));
    assert!(!chord.contains(&m));
    assert_eq!(voice(on(&mut a, 0, Mono, 74)), m);
    for (i, &v) in chord.iter().enumerate() {
        assert_eq!(a.slots()[v].note(), Some(n(60 + i as u8)));
        a.release(VoiceIdx::ALL[v]);
        assert!(!a.slots()[v].held());
    }
}

/// Rule 3: a full pool steals a released tail before a held note — a held
/// drone survives newer tails.
#[test]
fn full_pool_steals_a_tail_before_a_held_drone() {
    let mut a = Allocator::new(POOL_BUDGET);
    let drone = voice(on(&mut a, 0, Poly, 36)); // oldest, held
    let tails: Vec<usize> = (1..MAX_VOICES as u8)
        .map(|i| voice(on(&mut a, 1, Poly, 60 + i)))
        .collect();
    for &v in &tails {
        a.release(VoiceIdx::ALL[v]); // tails ring
    }
    let v = voice(on(&mut a, 2, Poly, 90));
    assert_eq!(v, tails[0], "the oldest tail, not the drone");
    assert_eq!(a.slots()[drone].note(), Some(n(36)));
    assert!(a.slots()[drone].held());
}

/// Rule 4 prefers a tail too: over the CPU budget, the oldest released
/// voice is stolen before an older held one.
#[test]
fn cpu_budget_steals_a_tail_before_a_held_note() {
    let modal = Cost(1_210);
    let fx = Cost(1_000);
    let mut a = Allocator::new(BUDGET);
    let drone = voice(a.note_on(PartId::ALL[0], Poly, n(36), modal, fx));
    let rest: Vec<usize> = (1..4)
        .map(|i| voice(a.note_on(PartId::ALL[0], Poly, n(60 + i), modal, fx)))
        .collect();
    a.release(VoiceIdx::ALL[rest[1]]);
    a.release(VoiceIdx::ALL[rest[2]]);
    assert_eq!(
        a.note_on(PartId::ALL[1], Poly, n(70), modal, fx),
        Alloc::Voice(VoiceIdx::ALL[rest[1]])
    );
    assert!(a.slots()[drone].held());
}

#[test]
fn allocator_honours_the_budget_it_was_given() {
    const MODAL: Cost = Cost(1_210);
    const FX: Cost = Cost(600);
    let sounding = |cpu_hz: u32| {
        let mut a = Allocator::new(SampleBudget::for_cpu(cpu_hz));
        for i in 0..MAX_VOICES as u8 {
            a.note_on(PartId::ALL[usize::from(i) % 6], Poly, n(60 + i), MODAL, FX);
        }
        assert_eq!(a.budget(), SampleBudget::for_cpu(cpu_hz));
        a.slots().iter().filter(|s| !s.is_free()).count()
    };
    // Rev V at 80 % (ADR 0343): (8,000 - 600) / 1,210 = 6.1.
    assert_eq!(sounding(480_000_000), 6);
    assert_eq!(sounding(400_000_000), 5);
}

/// Rule 2 with no voice free takes the dying voice nearest the end of its
/// fade: the one shed first.
#[test]
fn a_note_on_takes_the_dying_voice_shed_first() {
    let mut a = Allocator::new(POOL_BUDGET);
    let fx = Cost(600);
    // A cost at which `live` voices are just over the budget and one fewer fit.
    let room = POOL_BUDGET.as_cost().0 - fx.0;
    let one_over = |live: usize| Cost(room / (live as u32 - 1));
    for i in 0..MAX_VOICES as u8 {
        on(&mut a, 0, Poly, 60 + i);
    }
    for v in 0..MAX_VOICES {
        a.recost(VoiceIdx::ALL[v], one_over(MAX_VOICES)); // one must go
    }
    let first = a.shed(fx).map(VoiceIdx::index).unwrap();
    assert_eq!(a.shed(fx).map(VoiceIdx::index), None);
    for v in 0..MAX_VOICES {
        a.recost(VoiceIdx::ALL[v], one_over(MAX_VOICES - 1)); // another must go
    }
    let second = a.shed(fx).map(VoiceIdx::index).unwrap();
    assert_eq!(a.shed(fx).map(VoiceIdx::index), None);
    assert_ne!(first, second);
    for v in 0..MAX_VOICES {
        a.recost(VoiceIdx::ALL[v], Cost(100));
    }
    assert_eq!(voice(on(&mut a, 1, Poly, 80)), first);
}

/// UAT (2026-09-30): a re-struck key re-plucks its own string,
/// held or ringing, as a guitarist's does; another Part's same note takes
/// a voice of its own.
#[test]
fn a_restruck_key_reuses_its_voice() {
    let mut a = Allocator::new(BUDGET);
    let first = voice(on(&mut a, 0, Poly, 48));
    on(&mut a, 0, Poly, 52);
    assert_eq!(voice(on(&mut a, 0, Poly, 48)), first, "held");
    a.release(VoiceIdx::ALL[first]);
    assert_eq!(voice(on(&mut a, 0, Poly, 48)), first, "ringing");
    assert_ne!(voice(on(&mut a, 1, Poly, 48)), first, "another Part");
}

/// Steals take the oldest ringing tail before any held note, whatever
/// Part it is on.
#[test]
fn a_steal_takes_the_oldest_tail_first() {
    let mut a = Allocator::new(BUDGET);
    for i in 0..MAX_VOICES as u8 {
        on(&mut a, 0, Poly, 40 + i);
    }
    a.release(VoiceIdx::ALL[5]);
    a.release(VoiceIdx::ALL[3]);
    assert_eq!(voice(on(&mut a, 1, Poly, 90)), 3, "the older of the tails");
}

/// A re-strike the budget won't take on its own voice falls through to
/// the usual rules: here the older, dearer tail is stolen for it.
#[test]
fn a_restrike_over_budget_steals_as_any_note_does() {
    let mut a = Allocator::new(BUDGET);
    let total = BUDGET.as_cost().0;
    // Everything but 1,000 cycles reserved: a dear tail, then the key.
    let reserved = Cost(total - 1_000);
    let tail = voice(a.note_on(PartId::ALL[0], Poly, n(40), Cost(700), reserved));
    a.release(VoiceIdx::ALL[tail]);
    let key = voice(a.note_on(PartId::ALL[0], Poly, n(48), Cost(300), reserved));
    // Re-struck at 650: its own voice frees 300 (700 + 650 > 1,000); the
    // tail frees 700 (300 + 650 fits).
    let got = voice(a.note_on(PartId::ALL[0], Poly, n(48), Cost(650), reserved));
    assert_eq!(got, tail, "the tail stolen, key {key}");
}

#[test]
fn cost_pct_is_the_booked_share_of_the_budget() {
    let budget = BUDGET.as_cost().0;
    let pct = |c: u32| (u64::from(c) * 100 / u64::from(budget)) as u8;
    let fx = Cost(1_000);
    let mut a = Allocator::new(BUDGET);
    assert_eq!(a.cost_pct(fx), pct(1_000), "the FX bus alone");
    for i in 0..2 {
        let _ = a.note_on(PartId::ALL[0], Poly, n(60 + i), Cost(1_210), fx);
    }
    assert_eq!(a.cost_pct(fx), pct(1_000 + 2 * 1_210));
    assert_eq!(Allocator::new(BUDGET).cost_pct(BUDGET.as_cost()), 100);
    assert_eq!(
        Allocator::new(BUDGET).cost_pct(Cost(u32::MAX)),
        u8::MAX,
        "saturates"
    );
}

/// ADR 0117: a knob glide's extra counts toward admission but never sheds.
#[test]
fn a_glide_bills_admission_but_never_sheds() {
    let budget = SampleBudget::for_cpu(CPU_HZ_REV_V);
    let each = Cost(budget.as_cost().0 / MAX_VOICES as u32);
    let mut a = Allocator::new(budget);
    for k in 0..MAX_VOICES as u8 {
        on(&mut a, 0, Poly, 40 + k);
    }
    for v in 0..MAX_VOICES {
        a.recost(VoiceIdx::ALL[v], each);
    }
    assert!(a.shed(Cost::ZERO).is_none(), "fits at the steady bill");
    for v in 0..MAX_VOICES {
        a.recost_with_glide(VoiceIdx::ALL[v], each, Cost(50));
    }
    assert!(a.shed(Cost::ZERO).is_none(), "a glide sheds nothing");
    assert!(a.sounding_cost().0 > budget.as_cost().0, "but it is billed");
}

// ---------------------------------------------------------------------------
// A DRUM hit's voice (ADR 0280): a pad with live voices of its own, a
// STACK pad, ends its own oldest tail when it needs room, never another
// pad's; a pad with none steals as rule 3 does.
// ---------------------------------------------------------------------------

use chimera_core::voice_alloc::{Steal, VoiceIdx, VoiceSet};

/// Part 0's pool: voice 0 another pad's, the oldest; voices 1–7 one
/// pad's, stacked (the allocator knows pads only by `own`; each booked
/// under its own key, as `note_on` re-strikes a key). `own`: that pad's.
fn stacked() -> (Allocator, Steal) {
    let mut a = Allocator::new(POOL_BUDGET);
    on(&mut a, 0, Poly, 1);
    let mut own = VoiceSet::EMPTY;
    for i in 1..MAX_VOICES as u8 {
        let v = voice(a.note_on(PartId::ALL[0], Poly, n(10 + i), NOTE_COST, NONE));
        own = own.with(VoiceIdx::new(v).unwrap());
    }
    (a, Steal::Only(own))
}

#[test]
fn every_voice_is_in_the_pool_and_any_steals_from_it() {
    for v in VoiceIdx::ALL {
        assert!(VoiceSet::ALL.contains(v));
        assert!(!VoiceSet::EMPTY.contains(v));
    }
    assert_eq!(Steal::Any.pool(), VoiceSet::ALL);
    let (v1, v2) = (VoiceIdx::ALL[1], VoiceIdx::ALL[2]);
    let mine = Steal::Any.mine(v1).mine(v2);
    assert_eq!(mine, Steal::Only(VoiceSet::EMPTY.with(v1).with(v2)));
    assert!(!mine.pool().contains(VoiceIdx::ALL[0]));
}

#[test]
fn a_stacked_pad_ends_its_own_oldest_voice() {
    let (a, own) = stacked();
    let v = a
        .pick_hit(PartId::ALL[0], Poly, n(0), NOTE_COST, NONE, own)
        .map(VoiceIdx::index);
    assert_eq!(v, Some(1), "pad 1's oldest, not pad 2's older voice 0");
}

#[test]
fn a_stacked_pad_ends_its_own_tail_before_its_held_voice() {
    let (mut a, own) = stacked();
    a.release(VoiceIdx::ALL[0]);
    a.release(VoiceIdx::ALL[4]);
    let v = a
        .pick_hit(PartId::ALL[0], Poly, n(0), NOTE_COST, NONE, own)
        .map(VoiceIdx::index);
    assert_eq!(v, Some(4), "its own tail, not pad 2's tail");
}

#[test]
fn a_pad_with_no_voice_steals_as_rule_3() {
    let (a, _) = stacked();
    let v = a
        .pick_hit(PartId::ALL[0], Poly, n(2), NOTE_COST, NONE, Steal::Any)
        .map(VoiceIdx::index);
    assert_eq!(v, Some(0), "the oldest voice, as `pick`");
    assert_eq!(
        v,
        a.pick(PartId::ALL[0], Poly, n(2), NOTE_COST, NONE)
            .map(VoiceIdx::index)
    );
}

#[test]
fn a_stacked_pad_takes_a_free_voice_first() {
    let mut a = Allocator::new(BUDGET);
    let v = voice(on(&mut a, 0, Poly, 0));
    let own = Steal::Only(VoiceSet::EMPTY.with(VoiceIdx::new(v).unwrap()));
    let got = a
        .pick_hit(PartId::ALL[0], Poly, n(0), NOTE_COST, NONE, own)
        .map(VoiceIdx::index);
    assert_ne!(
        got,
        Some(v),
        "STACK keeps its voice while the pool has room"
    );
    assert!(got.is_some_and(|g| a.slots()[g].is_free()));
}

/// Its own voice frees too little and another pad's would free enough:
/// refused, nothing taken from the other pad.
#[test]
fn a_stacked_pad_never_takes_another_pads_voice() {
    let mut a = Allocator::new(BUDGET);
    let fx = Cost(1_000);
    // Pad 2's big voice, oldest; pad 1's small one; the pool's budget full.
    voice(a.note_on(PartId::ALL[0], Poly, n(1), Cost(5_000), fx));
    let v = voice(a.note_on(PartId::ALL[0], Poly, n(0), Cost(500), fx));
    let own = Steal::Only(VoiceSet::EMPTY.with(VoiceIdx::new(v).unwrap()));
    let big = Cost(1_500);
    assert_eq!(
        a.pick(PartId::ALL[0], Poly, n(0), big, fx)
            .map(VoiceIdx::index),
        Some(0),
        "rule 3 takes pad 2's"
    );
    assert_eq!(
        a.pick_hit(PartId::ALL[0], Poly, n(0), big, fx, own)
            .map(VoiceIdx::index),
        None
    );
}
