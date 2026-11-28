// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ---------------------------------------------------------------------------
// DRUM's hits (ADR 0280) inside the cap
// ---------------------------------------------------------------------------

/// Part 0 capped at 3: another Part's voice is older, voices are free.
fn drum_at_cap() -> (Allocator, VoiceSet) {
    let mut a = limited(&[capped(0, 3)]);
    on(&mut a, 1, 50);
    let mut own = VoiceSet::EMPTY;
    for i in 0..3 {
        let v = voice(on(&mut a, 0, 10 + i));
        if i > 0 {
            own = own.with(VoiceIdx::new(v).unwrap());
        }
    }
    (a, own)
}

#[test]
fn a_stack_pad_at_the_cap_ends_its_own_oldest() {
    let (a, own) = drum_at_cap();
    assert_eq!(
        a.pick_hit(part(0), Poly, n(0), NOTE_COST, NONE, Steal::Only(own))
            .map(VoiceIdx::index),
        Some(2)
    );
}

#[test]
fn a_pad_with_no_voice_at_the_cap_ends_the_parts_oldest() {
    let (a, _) = drum_at_cap();
    assert_eq!(
        a.pick_hit(part(0), Poly, n(0), NOTE_COST, NONE, Steal::Any)
            .map(VoiceIdx::index),
        Some(1),
        "the Part's oldest, not Part 1's older voice 0 nor a free one"
    );
}
