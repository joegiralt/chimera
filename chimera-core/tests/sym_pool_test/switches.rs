// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Part 1 holds String notes `notes`, one a block; each is booked on a
/// voice, oldest first. Part 2 (Sympathetic) holds `older` before them.
fn held_strings(older: &[u8], notes: &[u8]) -> Stage {
    let mut s = Stage::new(&[
        (modal(ResonatorMode::String), PartMode::Poly),
        (sym(), PartMode::Poly),
    ]);
    for &n in older {
        s.on(1, n);
        s.block();
    }
    for &n in notes {
        s.on(0, n);
        s.block();
    }
    s
}

/// A switch onto Sympathetic restarts every held note after its fade;
/// newest first they take the free slots, so the last four played ring
/// and the rest play bare. With Part 2 holding two slots, only the newest
/// two ring, and Part 2's notes ring on untouched: nothing is evicted.
#[test]
fn switch_gives_the_last_four_played_a_halo() {
    for (older, halos) in [(&[][..], 4), (&[72, 76][..], 2)] {
        let notes: Vec<u8> = (60..66).collect();
        let mut s = held_strings(older, &notes);
        s.block();
        let voices: Vec<usize> = notes.iter().map(|&n| s.voice_of(0, n)).collect();
        let holders: Vec<usize> = older.iter().map(|&n| s.voice_of(1, n)).collect();
        let before = s.inst.rebuilds();

        *s.shared.parts[0].params = sym();
        for _ in 0..FADE_BLOCKS + 1 {
            s.block();
        }
        let (kinds, active, rings) = (s.inst.slot_kinds(), s.inst.active(), s.inst.rings());
        for (i, &v) in voices.iter().enumerate() {
            let n = notes[i];
            assert_eq!(kinds[v], SYM, "{n} restarts on Sympathetic");
            assert!(active[v], "{n} sounds");
            assert_eq!(rings[v], i >= notes.len() - halos, "{n}'s halo");
            let d = s.inst.rebuilds()[v].wrapping_sub(before[v]);
            assert_eq!(d, 2, "{n}: the fade end's rest, then the note");
        }
        for &h in &holders {
            assert!(active[h] && rings[h], "Part 2 rings on");
            assert_eq!(s.inst.rebuilds()[h], before[h], "Part 2 untouched");
        }
        assert_eq!(s.inst.allocator().refused(), 0, "nothing refused or lost");

        for &n in &notes {
            s.off(0, n);
        }
        for &n in older {
            s.off(1, n);
        }
        s.until_idle(HALO_RINGS);
        assert_eq!(s.inst.sym().free(), SYM_SLOTS);
    }
}

#[test]
fn a_resting_voice_gives_its_slot_back() {
    let mut p = sym();
    p.modal_mut().expect("a MODAL Sound").damp = chimera_core::dsp::modal::damp_from_v1_decay(0.3);
    let mut s = Stage::new(&[(p, PartMode::Poly)]);
    s.on(0, 60);
    let v = s.voice_of(0, 60);
    s.block();
    assert_eq!(s.inst.sym().lent(), 1);
    // Released, it rings down on its own: no fade, no reset.
    s.off(0, 60);
    for _ in 0..HALO_RINGS {
        let r = s.inst.rebuilds()[v];
        s.block();
        if !s.inst.active()[v] {
            assert_eq!(s.inst.rebuilds()[v], r.wrapping_add(1), "one rest rebuild");
            assert_eq!(
                s.inst.slot_kinds()[v],
                SlotKind::Modal(ResonatorMode::String)
            );
            assert_eq!(s.inst.sym().free(), SYM_SLOTS);
            return;
        }
    }
    panic!("the note never ends");
}

/// A Mono Sympathetic Part with the pool full keeps its one voice: its
/// notes play bare there, retriggered in place, and take nothing from the
/// ringing Part.
#[test]
fn a_mono_part_keeps_one_voice() {
    let mut s = Stage::new(&[(sym(), PartMode::Mono), (sym(), PartMode::Poly)]);
    for n in [48, 50, 52, 53] {
        s.on(1, n);
        s.block();
    }
    s.on(0, 60);
    s.block();
    let m = s.voice_of(0, 60);
    let others = [48, 50, 52, 53].map(|n| s.voice_of(1, n));
    for n in [62, 64] {
        s.on(0, n);
        for _ in 0..FADE_BLOCKS + 2 {
            s.block();
            assert_eq!(s.voices_of(0), 1, "after {n}: one voice for Part 1");
        }
        assert_eq!(s.voice_of(0, n), m, "{n}: its own voice");
        assert!(s.inst.active()[m] && !s.inst.rings()[m], "{n} sounds bare");
        for &o in &others {
            assert!(s.inst.active()[o] && s.inst.rings()[o]);
        }
    }
}
