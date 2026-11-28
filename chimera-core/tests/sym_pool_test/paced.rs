// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A full pool plus a low Sympathetic note: no block's model passes its
/// deadline, the clear spread over the blocks with room, and the note
/// sounds within six blocks (8 ms).
#[test]
fn a_low_note_on_a_full_pool_keeps_every_block_under_its_deadline() {
    let mut s = loaded();
    s.on(4, 0);
    let (mut first, mut clearing) = (None, 0);
    for b in 0..16 {
        s.block();
        let c = take_cleared_bytes();
        clearing += usize::from(c > 0);
        let m = model(&s, c);
        assert!(
            m <= deadline(),
            "block {b}: {m} > {} ({c} B cleared)",
            deadline()
        );
        if first.is_none() && s.inst.part_bus(4).iter().any(|&x| x != 0.0) {
            first = Some(b);
        }
    }
    assert_eq!(s.inst.allocator().refused(), 0, "the note is admitted");
    let first = first.expect("the note sounds");
    assert!(clearing >= 2, "the clear spread: {clearing} blocks");
    assert!(first <= 6, "it starts within ~8 ms: block {first}");
}

/// The note sounds as alone once its strings are clear: nothing of the
/// MIDI 0 note's lines left in it.
#[test]
fn a_paced_note_sounds_as_alone() {
    let mut s = loaded();
    s.on(4, 0);
    s.block();
    let got = from_first_sound(&mut s, 4, 24);
    let mut a = Stage::new(&vec![(sym(), PartMode::Poly); 5]);
    short_part(&mut a, 4);
    a.on(4, 0);
    a.block();
    assert_eq!(got, from_first_sound(&mut a, 4, 24));
}

/// The note let go and struck again while its strings clear: it sounds
/// once, as alone, and the pool's books stay whole (`Stage::block`).
#[test]
fn a_note_retriggered_mid_clear_sounds_once_as_alone() {
    let mut s = loaded();
    s.on(4, 0);
    // Until its clear has begun (its voice's fade first), still silent.
    for _ in 0..8 {
        s.block();
        if take_cleared_bytes() > 0 {
            break;
        }
    }
    assert!(
        s.inst.part_bus(4).iter().all(|&x| x == 0.0),
        "still clearing"
    );
    s.off(4, 0);
    s.on(4, 0);
    s.block();
    let got = from_first_sound(&mut s, 4, 24);
    let mut a = Stage::new(&vec![(sym(), PartMode::Poly); 5]);
    short_part(&mut a, 4);
    a.on(4, 0);
    a.block();
    assert_eq!(got, from_first_sound(&mut a, 4, 24));
    assert_eq!(s.voices_of(4), 1, "one voice");
}
