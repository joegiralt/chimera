// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ---------------------------------------------------------------------------
// RESERVE
// ---------------------------------------------------------------------------

/// Part 0 holds 4 voices on RESERVE 4; Part 1 fills the pool. Part 1's
/// next note takes its own oldest, not Part 0's older voice.
#[test]
fn a_reserved_part_keeps_its_voices() {
    let mut a = limited(&[reserved(0, 4)]);
    for i in 0..4 {
        on(&mut a, 0, 60 + i);
    }
    for i in 0..MAX_VOICES as u8 - 4 {
        on(&mut a, 1, 70 + i);
    }
    assert_eq!(voice(on(&mut a, 1, 80)), 4);
    assert_eq!(voice(on(&mut a, 2, 90)), 5, "nor does any other Part");
    assert!((0..4).all(|v| a.slots()[v].part() == Some(part(0))));
}

/// Above its reserve a Part loses voices one at a time, down to it.
#[test]
fn a_part_above_its_reserve_loses_down_to_it() {
    let mut a = limited(&[reserved(0, 2)]);
    for i in 0..5 {
        on(&mut a, 0, 60 + i);
    }
    for i in 0..MAX_VOICES as u8 - 5 {
        on(&mut a, 1, 70 + i);
    }
    let got: Vec<usize> = (0..4).map(|i| voice(on(&mut a, 1, 80 + i))).collect();
    assert_eq!(got, [0, 1, 2, 5], "three of Part 0's, then Part 1's own");
}

/// ADR 0281 (2026-11-18): RESERVE guards held notes only. A
/// guarded Part's released tail is fair game for another Part, and only
/// its held notes count toward the reserve.
#[test]
fn a_tail_of_a_guarded_part_is_fair_game() {
    let mut a = limited(&[reserved(0, 1)]);
    on(&mut a, 0, 60);
    a.release(VoiceIdx::ALL[0]);
    for i in 0..MAX_VOICES as u8 - 1 {
        on(&mut a, 1, 70 + i);
    }
    assert_eq!(voice(on(&mut a, 1, 90)), 0, "Part 1's tail, oldest first");
}

/// Two held notes and a tail on RESERVE 2: the held ones count, so the
/// Part is at its reserve and both held notes are guarded; the tail goes.
#[test]
fn only_held_notes_count_toward_the_reserve() {
    let mut a = limited(&[reserved(0, 2)]);
    for i in 0..3 {
        on(&mut a, 0, 60 + i);
    }
    a.release(VoiceIdx::ALL[2]);
    for i in 0..MAX_VOICES as u8 - 3 {
        on(&mut a, 1, 70 + i);
    }
    assert_eq!(voice(on(&mut a, 1, 80)), 2, "the tail");
    assert_eq!(
        voice(on(&mut a, 1, 81)),
        3,
        "then Part 2's own: both held guarded"
    );
}

#[test]
fn every_voice_guarded_refuses_another_part() {
    let mut a = limited(&[reserved(0, MAX_VOICES as u8)]);
    for i in 0..MAX_VOICES as u8 {
        on(&mut a, 0, 60 + i);
    }
    assert_eq!(on(&mut a, 1, 80), Alloc::Refused);
    assert_eq!(voice(on(&mut a, 0, 80)), 0, "its own note still steals");
}

/// A reserve holds no free voice back.
#[test]
fn a_reserve_takes_nothing_while_voices_are_free() {
    let mut a = limited(&[reserved(0, MAX_VOICES as u8)]);
    let got: Vec<usize> = (0..MAX_VOICES as u8)
        .map(|i| voice(on(&mut a, 1, 60 + i)))
        .collect();
    assert_eq!(got, (0..MAX_VOICES).collect::<Vec<_>>());
    assert_eq!(voice(on(&mut a, 0, 80)), 0, "Part 0 steals Part 1's oldest");
}

/// A reserve set while the Part sounds guards it from the next steal on.
#[test]
fn a_reserve_raised_mid_note_guards_from_then_on() {
    let mut a = limited(&[]);
    for i in 0..4 {
        on(&mut a, 0, 60 + i);
    }
    for i in 0..MAX_VOICES as u8 - 4 {
        on(&mut a, 1, 70 + i);
    }
    assert_eq!(voice(on(&mut a, 1, 80)), 0, "unguarded: Part 1's oldest");
    a.set_shares(Shares::from_parts(&asks(&[reserved(0, 3)])));
    assert_eq!(voice(on(&mut a, 1, 81)), 4, "guarded: Part 2's own");
}
