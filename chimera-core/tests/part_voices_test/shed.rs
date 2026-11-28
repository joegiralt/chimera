// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ---------------------------------------------------------------------------
// Shed
// ---------------------------------------------------------------------------

/// Part 1's older held notes, Part 0's newer ones on RESERVE 4: a shed
/// takes Part 1's newest held note before any guarded one (today's order
/// would take Part 0's newest first), and a guarded voice only once none
/// else is left.
#[test]
fn a_shed_takes_guarded_voices_last() {
    let fill = |a: &mut Allocator| {
        for i in 0..4 {
            on(a, 1, 70 + i);
        }
        for i in 0..4 {
            on(a, 0, 60 + i);
        }
    };
    let mut plain = Allocator::new(BUDGET);
    fill(&mut plain);
    assert_eq!(
        plain.shed_one(|_| true),
        VoiceIdx::new(7),
        "today: the newest"
    );
    let mut a = limited(&[reserved(0, 4)]);
    fill(&mut a);
    let order: Vec<usize> = std::iter::from_fn(|| a.shed_one(|_| true))
        .map(VoiceIdx::index)
        .collect();
    assert_eq!(order, [3, 2, 1, 0, 7, 6, 5, 4]);
}

/// A guarded Part's tail is shed as any tail is, ahead of every held note.
#[test]
fn a_guarded_parts_tail_sheds_first() {
    let mut a = limited(&[reserved(0, 4)]);
    for i in 0..3 {
        on(&mut a, 0, 60 + i);
    }
    a.release(VoiceIdx::ALL[0]);
    on(&mut a, 1, 70);
    assert_eq!(a.shed_one(|_| true), VoiceIdx::new(0));
}

/// A dying voice no longer counts: under the cap again, the note takes a
/// free voice.
#[test]
fn a_shed_voice_leaves_the_cap() {
    let mut a = limited(&[capped(0, 2)]);
    on(&mut a, 0, 60);
    on(&mut a, 0, 61);
    a.kill(VoiceIdx::ALL[0]);
    assert_eq!(voice(on(&mut a, 0, 62)), 2);
}
