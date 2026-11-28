// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Part 1 holds four Sympathetic notes, one a block from block 0, each
/// ringing a slot: the pool is full. Rendered to block 9.
fn four_held() -> Stage {
    let mut s = Stage::new(&vec![(sym(), PartMode::Poly); 3]);
    for (b, n) in [48, 50, 52, 53].into_iter().enumerate() {
        s.on(0, n);
        s.block();
        assert!(s.inst.rings()[s.voice_of(0, n)], "block {b}: {n} rings");
    }
    for _ in 4..10 {
        s.block();
    }
    s
}

/// With every slot held, a fifth Sympathetic note plays at once on a
/// voice of its own, bare: the main string alone.
#[test]
fn fifth_note_plays_bare_while_four_ring() {
    let mut s = four_held();
    s.on(1, 55);
    let v = s.voice_of(1, 55);
    s.block();
    assert_eq!(s.inst.slot_kinds()[v], SYM);
    assert!(s.inst.active()[v], "55 sounds at once");
    assert!(!s.inst.rings()[v], "55 is bare");
    assert_eq!(s.inst.sym().lent(), SYM_SLOTS);
    assert!(peak(s.inst.part_bus(1)) > 0.0);
    let bare = from_first_sound(&mut s, 1, 8);
    assert_ne!(bare, alone(1, &sym(), 55, 8), "no halo: not 55 on a slot");
}

/// A fifth note fades, steals and ends nothing: the four ringing notes'
/// bus is bit-identical to the same four with no fifth note.
#[test]
fn nothing_is_faded_or_stolen_for_the_pool() {
    let run = |fifth: bool| {
        let mut s = four_held();
        if fifth {
            s.on(1, 55);
        }
        let r = s.inst.rebuilds();
        let bus: Vec<Bits> = (0..20)
            .map(|_| {
                s.block();
                s.bus(0)
            })
            .collect();
        for n in [48, 50, 52, 53] {
            let v = s.voice_of(0, n);
            assert!(s.inst.active()[v] && s.inst.rings()[v], "{n} rings on");
            assert_eq!(s.inst.rebuilds()[v], r[v], "{n} is never rebuilt");
        }
        assert_eq!(s.inst.allocator().refused(), 0, "nothing refused or lost");
        bus
    };
    assert_eq!(run(true), run(false));
}

/// A slot freed while a bare note sounds goes to the next new note; the
/// bare note keeps playing bare.
#[test]
fn a_freed_slot_goes_to_the_next_new_note_not_a_ringing_bare_one() {
    let mut s = Stage::new(&vec![(sym(), PartMode::Poly); 2]);
    short_sym(&mut s, 2);
    for n in [48, 50, 52, 53] {
        s.on(0, n);
    }
    s.on(1, 55);
    s.block();
    let bare = s.voice_of(1, 55);
    assert!(!s.inst.rings()[bare]);
    s.off(0, 48);
    for _ in 0..4 {
        s.block();
    }
    assert_eq!(s.inst.sym().free(), 1, "48's slot is back");
    assert!(
        !s.inst.rings()[bare] && s.inst.active()[bare],
        "55 plays on, bare"
    );
    s.on(1, 57);
    s.block();
    let v = s.voice_of(1, 57);
    assert!(s.inst.rings()[v], "57 takes the freed slot");
    assert!(!s.inst.rings()[bare], "55 stays bare");
}

/// However long it rings, a bare note is never rebuilt to take a slot
/// that comes free: a halo is fixed when a note starts.
#[test]
fn a_bare_note_never_gains_a_halo() {
    let mut s = Stage::new(&vec![(sym(), PartMode::Poly); 2]);
    short_sym(&mut s, 1);
    for n in [48, 50, 52, 53] {
        s.on(0, n);
    }
    s.on(1, 55);
    s.block();
    let v = s.voice_of(1, 55);
    let r = s.inst.rebuilds()[v];
    for n in [48, 50, 52, 53] {
        s.off(0, n);
    }
    for _ in 0..100 {
        s.block();
        assert!(!s.inst.rings()[v], "55 gained a halo");
    }
    assert_eq!(s.inst.sym().free(), SYM_SLOTS);
    assert!(s.inst.active()[v], "55 still sounds");
    assert_eq!(s.inst.rebuilds()[v], r, "never rebuilt");
}
