// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ---------------------------------------------------------------------------
// MAX VOICES
// ---------------------------------------------------------------------------

#[test]
fn at_its_cap_a_part_steals_its_own_oldest_with_voices_free() {
    let mut a = limited(&[capped(0, 2)]);
    assert_eq!(voice(on(&mut a, 0, 60)), 0);
    assert_eq!(voice(on(&mut a, 0, 61)), 1);
    assert_eq!(
        voice(on(&mut a, 0, 62)),
        0,
        "its own oldest, not a free one"
    );
    assert_eq!(a.slots()[0].note(), Some(n(62)));
    // Another Part is not capped by it.
    assert_eq!(voice(on(&mut a, 1, 70)), 2);
}

#[test]
fn at_its_cap_its_tail_goes_before_its_held_note() {
    let mut a = limited(&[capped(0, 2)]);
    on(&mut a, 0, 60);
    on(&mut a, 0, 61);
    a.release(VoiceIdx::ALL[1]);
    assert_eq!(voice(on(&mut a, 0, 62)), 1);
}

#[test]
fn a_restrike_at_the_cap_takes_its_key_back() {
    let mut a = limited(&[capped(0, 2)]);
    on(&mut a, 0, 60);
    on(&mut a, 0, 61);
    assert_eq!(voice(on(&mut a, 0, 61)), 1);
}

/// I2: MODE switched MONO→POLY while its one voice rang. At a cap of 1
/// that mono voice is the Part's only one: a Poly note reuses it, never
/// refused with voices free.
#[test]
fn a_capped_part_reuses_its_leftover_mono_voice() {
    let mut a = limited(&[capped(0, 1)]);
    let mono = voice(a.note_on(
        part(0),
        chimera_core::part::PartMode::Mono,
        n(60),
        NOTE_COST,
        NONE,
    ));
    let got = a.note_on(part(0), Poly, n(62), NOTE_COST, NONE);
    assert_eq!(
        got,
        Alloc::Voice(VoiceIdx::ALL[mono]),
        "its own voice, not refused"
    );
    assert_eq!(a.slots()[mono].note(), Some(n(62)));
    // Another Part's mono voice is still never stolen.
    let mut b = limited(&[capped(0, 1)]);
    b.note_on(
        part(1),
        chimera_core::part::PartMode::Mono,
        n(50),
        NOTE_COST,
        NONE,
    );
    let v = voice(b.note_on(part(0), Poly, n(62), NOTE_COST, NONE));
    assert_ne!(b.slots()[v].part(), Some(part(1)));
}

/// MODE switched POLY→MONO with three voices ringing on a cap of 2:
/// the Mono note takes one of the Part's own, the others' untouched.
#[test]
fn a_mode_switch_with_voices_sounding_keeps_to_the_part() {
    let mut a = limited(&[capped(0, 2)]);
    on(&mut a, 1, 40);
    on(&mut a, 0, 60);
    on(&mut a, 0, 61);
    let v = voice(a.note_on(
        part(0),
        chimera_core::part::PartMode::Mono,
        n(70),
        NOTE_COST,
        NONE,
    ));
    assert_eq!(a.slots()[v].part(), Some(part(0)));
    assert!(v == 1 || v == 2, "one of its own: {v}");
    assert_eq!(a.slots()[0].note(), Some(n(40)), "Part 2's voice kept");
}

/// A cap lowered under the voices already sounding ends none of them:
/// the next note steals the Part's own; raised again, it grows.
#[test]
fn a_cap_lowered_mid_note_takes_effect_at_the_next_note() {
    let mut a = limited(&[]);
    for i in 0..4 {
        on(&mut a, 0, 60 + i);
    }
    a.set_shares(Shares::from_parts(&asks(&[capped(0, 2)])));
    assert_eq!(
        a.slots()
            .iter()
            .filter(|s| s.part() == Some(part(0)))
            .count(),
        4
    );
    assert_eq!(voice(on(&mut a, 0, 70)), 0, "its own oldest");
    a.set_shares(Shares::from_parts(&asks(&[capped(0, 6)])));
    assert_eq!(voice(on(&mut a, 0, 71)), 4, "a free voice again");
}

/// Its own oldest frees too little for the note: refused, nothing else
/// taken.
#[test]
fn at_its_cap_a_steal_that_doesnt_fit_is_refused() {
    let mut a = limited(&[capped(0, 1)]);
    let fx = Cost(1_000);
    a.note_on(part(0), Poly, n(60), Cost(500), fx);
    let room = a.budget().as_cost().0 - 1_000 - 500;
    assert_eq!(a.pick(part(0), Poly, n(61), Cost(room + 600), fx), None);
    assert_eq!(
        a.pick(part(0), Poly, n(61), Cost(room + 400), fx),
        Some(VoiceIdx::ALL[0])
    );
}
