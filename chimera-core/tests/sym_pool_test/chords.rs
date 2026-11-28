// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The chord played on Parts 1 to 4 at once, `blocks` blocks: each
/// Part's bus, the bytes cleared each block and each voice's rebuilds.
fn chord(mut s: Stage, blocks: usize) -> (Vec<Vec<Bits>>, Vec<usize>, Vec<[u16; MAX_VOICES]>) {
    let (mut buses, mut cleared, mut rebuilds) = (vec![Vec::new(); 4], Vec::new(), Vec::new());
    for (part, &n) in CHORD.iter().enumerate() {
        s.on(part, n);
    }
    for _ in 0..blocks {
        let before = s.inst.rebuilds();
        s.block();
        cleared.push(take_cleared_bytes());
        let after = s.inst.rebuilds();
        rebuilds.push(core::array::from_fn(|v| after[v].wrapping_sub(before[v])));
        for (part, bus) in buses.iter_mut().enumerate() {
            bus.push(s.bus(part));
        }
    }
    assert_eq!(s.inst.allocator().refused(), 0, "nothing refused or lost");
    (buses, cleared, rebuilds)
}

/// The block each Part first sounds in.
fn starts(buses: &[Vec<Bits>]) -> Vec<usize> {
    buses
        .iter()
        .map(|b| {
            b.iter()
                .position(|x| x.iter().any(|&s| s != 0))
                .expect("sounds")
        })
        .collect()
}

/// Every slot last played at MIDI 0: each note-on clears eight whole
/// rings, so the budget takes one a block and the chord starts a note a
/// block, never clearing more than the budget in any block.
#[test]
fn a_worst_case_chord_starts_a_note_a_block() {
    let (buses, cleared, rebuilds) = chord(after(0), 8);
    let mut at = starts(&buses);
    at.sort_unstable();
    assert_eq!(at, [0, 1, 2, 3]);
    for (b, &c) in cleared.iter().enumerate() {
        assert!(c <= SYM_CLEAR_BUDGET, "block {b}: {c} > {SYM_CLEAR_BUDGET}");
    }
    // Each block's room is spent: what a note leaves clears the next
    // one's lines ahead (ADR 0311), so the four blocks clear all four.
    assert!(
        cleared[..4].iter().sum::<usize>() > SYM_CLEAR_BUDGET * 3,
        "{cleared:?}"
    );
    for r in &rebuilds {
        assert!(r.iter().all(|&n| n <= 3), "{r:?}");
    }
}

/// Every slot last played at A4: four small clears fit one block, so the
/// chord starts at once.
#[test]
fn a_typical_chord_starts_at_once() {
    let (buses, cleared, _) = chord(after(69), 4);
    assert_eq!(starts(&buses), [0; 4]);
    assert!(cleared[0] <= SYM_CLEAR_BUDGET / 2, "{cleared:?}");
}

/// A note that waited plays as it would alone, from its first sound, and
/// starts from silence without a click: its step from the silence before
/// it is its own first step, as on a fresh `Instrument`.
#[test]
fn a_spread_chord_plays_each_note_as_alone() {
    let (buses, ..) = chord(after(0), 24);
    for (part, bus) in buses.iter().enumerate() {
        let from = starts(&buses)[part];
        let mut a = Stage::new(&vec![(sym(), PartMode::Poly); 4]);
        short_sym(&mut a, 4);
        a.on(part, CHORD[part]);
        a.block();
        let want = from_first_sound(&mut a, part, bus.len() - from);
        assert_eq!(bus[from..], want[..], "part {part}");

        let samples =
            |b: &[Bits]| -> Vec<f32> { b.iter().flatten().map(|&x| f32::from_bits(x)).collect() };
        let mut alone = vec![0.0];
        alone.extend(samples(&want));
        assert!(
            max_step(&samples(bus)) <= max_step(&alone),
            "part {part}: a click at its delayed start"
        );
    }
}

/// The pool full, a note on Part 2 waits for Part 3's fade on its voice;
/// then Part 2 becomes Sympathetic. `restart_switched` passes that voice
/// by (it sounds Part 3), so the note is placed when it starts: no slot
/// is free, so it plays bare. It never sits booked, held and silent.
#[test]
fn a_note_waiting_across_a_switch_to_sympathetic_is_placed() {
    let mut s = Stage::new(&[
        (sym(), PartMode::Poly),
        (modal(ResonatorMode::String), PartMode::Poly),
        (modal(ResonatorMode::String), PartMode::Poly),
    ]);
    // Part 3's four notes, the oldest, then Part 1's four Sympathetic:
    // eight voices, the pool full.
    for n in [36, 40, 43, 47] {
        s.on(2, n);
    }
    s.block();
    for n in [60, 64, 67, 71] {
        s.on(0, n);
    }
    s.block();
    assert_eq!(s.inst.sym().lent(), SYM_SLOTS);
    s.on(1, 50);
    let v = s.voice_of(1, 50);
    assert!(
        s.inst.active()[v],
        "50 waits for Part 3's fade on its voice"
    );
    *s.shared.parts[1].params = sym();
    let mut sounded = false;
    for _ in 0..12 {
        s.block();
        sounded |= peak(s.inst.part_bus(1)) > 0.0;
    }
    let held_silent = (0..MAX_VOICES).any(|u| {
        let slot = s.inst.allocator().slots()[u];
        slot.held() && slot.part() == Some(PartId::ALL[1]) && !s.inst.active()[u]
    });
    assert!(
        sounded || s.inst.allocator().refused() > 0,
        "50 sounds or is counted"
    );
    assert!(!held_silent, "no voice booked, held and silent");
}

/// Notes wait on the clear budget in the order they came: a small clear
/// behind two deferred worst-case ones doesn't start before them, in the
/// drain or after it.
#[test]
fn notes_waiting_on_the_clear_budget_keep_their_order() {
    let (buses, cleared, _) = chord(after_each([0, 0, 0, 69]), 8);
    assert_eq!(starts(&buses), [0, 1, 2, 2]);
    for (b, &c) in cleared.iter().enumerate() {
        assert!(c <= SYM_CLEAR_BUDGET, "block {b}: {c}");
    }
}

/// As above, but with every slot free: the waiting note, placed as it
/// starts on its now Sympathetic Part, rings.
#[test]
fn a_note_waiting_across_a_switch_takes_a_free_slot() {
    let mut s = Stage::new(&[
        (modal(ResonatorMode::String), PartMode::Poly),
        (modal(ResonatorMode::String), PartMode::Poly),
        (modal(ResonatorMode::String), PartMode::Poly),
    ]);
    for n in [36, 40, 43, 47] {
        s.on(2, n);
    }
    s.block();
    for n in [60, 64, 67, 71] {
        s.on(0, n);
    }
    s.block();
    assert_eq!(s.inst.sym().lent(), 0);
    s.on(1, 50);
    let v = s.voice_of(1, 50);
    assert!(
        s.inst.active()[v],
        "50 waits for Part 3's fade on its voice"
    );
    *s.shared.parts[1].params = sym();
    for _ in 0..FADE_BLOCKS + 3 {
        s.block();
    }
    assert!(s.inst.active()[v], "50 sounds");
    assert!(s.inst.rings()[v], "50 started with slots free: it rings");
}

/// Round-robin wrapped, so the chord lands on voices 6, 7, 0 and 1: the
/// budget's queue still starts them in the order they came, not by voice.
#[test]
fn the_budget_queue_is_served_by_age_not_voice_index() {
    let mut parts = vec![(sym(), PartMode::Poly); 4];
    parts.push((ParamSnapshot::for_engine(EngineType::Algo), PartMode::Poly));
    let mut s = Stage::new(&parts);
    short_sym(&mut s, 4);
    for part in 0..4 {
        s.on(part, 0);
    }
    s.block();
    for part in 0..4 {
        s.off(part, 0);
    }
    s.until_idle(50);
    // Two Algo notes move round-robin on by two.
    s.on(4, 60);
    s.on(4, 62);
    s.block();
    s.off(4, 60);
    s.off(4, 62);
    s.until_idle(20_000);
    let _ = take_cleared_bytes();
    let (buses, cleared, _) = chord(s, 8);
    assert_eq!(starts(&buses), [0, 1, 2, 3]);
    assert!(
        cleared.iter().all(|&c| c <= SYM_CLEAR_BUDGET),
        "{cleared:?}"
    );
}
