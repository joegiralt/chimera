// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Review Focus 3: a purged source still sounding comes back by itself
/// when its note ends.
#[test]
fn pending_hole_resolves_when_note_ends() {
    let (mut p, _) = Project::boxed();
    let r = sref(7, 9000);
    let id = store(&mut p, r);
    let cost = p.pool().source(id).unwrap().cost();
    let mut a = Audio::of(&p);
    a.note_on(id, audio(r).len());
    a.block();
    let gap = p.pool().free();
    let purged = p.purge_unused_sources(p.pool().table().sounding());
    assert_eq!(
        purged,
        Purged {
            freed: cost,
            retired: 1
        }
    );
    for _ in 0..8 {
        a.blocks(3);
        assert!(!p.sources_pass_with(|| false));
        assert_eq!(pending(&p), cost, "on the meter while it sounds");
        assert_eq!(p.pool().free(), gap);
    }
    while a.sounding() != 0 {
        a.block();
    }
    a.block();
    assert!(pass(&mut p, &mut a) > 0);
    assert_eq!(pending(&p), Cost::default());
    assert_eq!(
        p.pool().free(),
        Cost::of((gap.bytes() + cost.bytes()) as usize)
    );
    assert_eq!(p.unused_sources().count, 0, "no second purge");
    assert_eq!(a.voices[0].out, audio(r), "never cut");
}

#[test]
fn retire_never_cuts() {
    let (mut p, _) = Project::boxed();
    let (a, b) = (sref(10, 3000), sref(11, 5000));
    let ia = store(&mut p, a);
    let ib = store(&mut p, b);
    tape_sound(&mut p, "KEEP B", b);
    let mut au = Audio::of(&p);
    au.note_on(ia, audio(a).len());
    au.block();
    assert_eq!(
        p.purge_unused_sources(p.pool().table().sounding()).retired,
        1
    );
    assert!(p.pool().source(ia).is_none(), "out of the index at once");
    while au.sounding() != 0 {
        pass(&mut p, &mut au);
        au.block();
        let v = au.tok.begin_block();
        assert_eq!(v.bytes(ib), Some(&audio(b)[..]));
    }
    assert_eq!(au.voices[0].out, audio(a), "played to its end");
    au.blocks(2);
    pass(&mut p, &mut au);
    let v = au.tok.begin_block();
    assert_eq!(v.bytes(ia), None);
    assert_eq!(v.bytes(ib), Some(&audio(b)[..]), "moved, unchanged");
}

/// Retires the lowest source, `low`: the hole below the kept `above`.
fn hole_below(p: &mut Project, low: SourceRef, above: &[SourceRef]) -> SourceId {
    let id = store(p, low);
    for &r in above {
        store(p, r);
        tape_sound(p, "KEEP", r);
    }
    assert_eq!(p.purge_unused_sources(0).retired, 0);
    assert!(pending(p) > Cost::default());
    id
}

/// A note-on in a block that began before the close: the next block's
/// voices hold a moving id, so it nacks and reads on. Nothing moves, the
/// voice never waits, and the hole closes once the note ends.
#[test]
fn gate_recheck_catches_late_note_on() {
    let (mut p, _) = Project::boxed();
    let (a, b) = (sref(20, 2000), sref(21, 4000));
    let ia = hole_below(&mut p, a, &[b]);
    let ib = p.pool().find_source(b).unwrap();
    let table = p.pool().table();
    let mut au = Audio::of(&p);
    let (gap, held) = (p.pool().free(), pending(&p));
    let mut voice = Voice::on(ib, audio(b).len());

    // The block began open; the UI closes during it; the note starts.
    let e = {
        let v = au.tok.begin_block();
        let e = table.close_gate_for_test(ia.bit() | ib.bit());
        voice.block(&v, 0);
        e
    };
    au.tok.store_sounding(voice.sounding());
    // The next block's voices hold a moving id: a nack, and it reads on.
    voice.block(&au.tok.begin_block(), 1);
    au.tok.store_sounding(voice.sounding());
    assert_eq!(table.wait_for_test(e, || false), Answer::Nacked);
    table.open_gate_for_test();
    assert_eq!((p.pool().free(), pending(&p)), (gap, held), "nothing moved");
    assert_eq!(voice.held, 0);

    // The pool's pass won't close while it sounds; then it closes the hole.
    au.voices.push(voice);
    while au.sounding() != 0 {
        assert!(!p.sources_pass_with(|| false));
        assert_eq!(pending(&p), held, "nothing moves under the voice");
        au.block();
    }
    assert!(pass(&mut p, &mut au) > 0);
    assert_eq!(pending(&p), Cost::default());
    assert_eq!(au.voices[0].out, audio(b), "the unmoved source, throughout");
    assert_eq!(au.tok.begin_block().bytes(ib), Some(&audio(b)[..]));
}

/// A note-on on a moving source in the block that acks waits that block
/// only, and starts on the first block after the gate opens, its first
/// sample unchanged. Another source starts at once.
#[test]
fn gate_holds_note_on() {
    let (mut p, _) = Project::boxed();
    let (c, a, b) = (sref(30, 1500), sref(31, 2000), sref(32, 3000));
    let ic = store(&mut p, c);
    tape_sound(&mut p, "KEEP C", c);
    hole_below(&mut p, a, &[b]);
    let ib = p.pool().find_source(b).unwrap();
    let mut au = Audio::of(&p);
    let mut k = 0;
    assert!(p.sources_pass_with(|| {
        au.note_on(ib, audio(b).len());
        au.note_on(ic, audio(c).len());
        au.block();
        k += 1;
        k < 3
    }));
    assert_eq!(k, 1, "one block under the gate");
    let (moving, other) = (&au.voices[0], &au.voices[1]);
    assert_eq!(other.played, [0], "another source starts at once");
    assert!(
        moving.played.is_empty() && moving.held == 1,
        "held for the block"
    );
    au.block();
    let moving = &au.voices[0];
    assert_eq!(moving.played, [1], "the first block after open");
    assert_eq!(moving.out, audio(b)[..BLOCK], "first sample unchanged");
}

/// F1: a UI pass every 37 blocks (a 50 ms frame), a note-on on the moving
/// source landing with each close: none waits more than two blocks.
#[test]
fn held_blocks_at_most_two() {
    let (mut p, _) = Project::boxed();
    let mut au = Audio::of(&p);
    let mut of = Vec::new();
    let mut moves = 0;
    for i in 0..24u32 {
        // Each round a hole below a kept source B: L, then B above it,
        // then L purged.
        store(&mut p, sref(1000 + i, 300 + 50 * (i % 5)));
        let b = sref(2000 + i, 600);
        let ib = store(&mut p, b);
        tape_sound(&mut p, "KEEP", b);
        assert!(p.purge_unused_sources(0).freed > Cost::default());
        for n in 0..37 {
            if n % 9 == 0 {
                au.note_on(ib, audio(b).len());
                of.push(b);
            }
            au.block();
        }
        // The last note plays out: a pass skips while B sounds.
        au.blocks(20);
        let mut k = 0;
        if p.sources_pass_with(|| {
            au.note_on(ib, audio(b).len());
            au.block();
            k += 1;
            k < 3
        }) {
            moves += 1;
        }
        of.push(b);
        au.blocks(8);
    }
    let worst = au.voices.iter().map(|v| v.held).max().unwrap();
    eprintln!(
        "held blocks: at most {worst}, over {} voices, {moves} moves",
        au.voices.len()
    );
    assert_eq!(moves, 24);
    assert_eq!(worst, 1, "held {worst} blocks");
    for (v, b) in au.voices.iter().zip(&of) {
        assert_eq!(v.out, audio(*b)[..v.out.len()], "never a moved byte");
    }
}

/// F5: a note-on reaches a retired id under the closed gate. It waits,
/// finds its row gone, and ends; its id isn't reused while it is held.
#[test]
fn retired_id_never_reused_while_held() {
    let (mut p, _) = Project::boxed();
    let (a, b) = (sref(50, 2000), sref(51, 2000));
    let ia = hole_below(&mut p, a, &[b]);
    let mut au = Audio::of(&p);
    let mut k = 0;
    assert!(p.sources_pass_with(|| {
        au.note_on(ia, audio(a).len());
        au.block();
        k += 1;
        k < 3
    }));
    assert_eq!(au.voices[0].held, 1);
    assert_eq!(au.sounding(), ia.bit(), "held, so it sounds");
    let c = store(&mut p, sref(52, 100));
    assert_ne!(c, ia, "not while it is held");
    au.block();
    assert!(
        au.voices[0].gone && au.voices[0].out.is_empty(),
        "its row is gone"
    );
    au.blocks(2);
    p.sources_pass_with(|| false);
    assert_eq!(store(&mut p, sref(53, 100)), ia, "free once it has ended");
}

/// The spec's `compaction_waits_for_silence`: no source byte moves while
/// its bit is set; the hole stays pending, on the meter.
#[test]
fn compaction_waits_for_silence() {
    let (mut p, _) = Project::boxed();
    let (a, b) = (sref(60, 1000), sref(61, 60_000));
    hole_below(&mut p, a, &[b]);
    let ib = p.pool().find_source(b).unwrap();
    let held = pending(&p);
    let mut au = Audio::of(&p);
    au.note_on(ib, audio(b).len());
    au.block();
    let base = au.tok.begin_block().bytes(ib).unwrap().as_ptr();
    while au.sounding() != 0 {
        assert!(!p.sources_pass_with(|| false));
        assert_eq!(pending(&p), held);
        assert_eq!(
            au.tok.begin_block().bytes(ib).unwrap().as_ptr(),
            base,
            "unmoved"
        );
        au.block();
    }
    assert!(pass(&mut p, &mut au) > 0);
    assert_eq!(pending(&p), Cost::default());
    assert_ne!(au.tok.begin_block().bytes(ib).unwrap().as_ptr(), base);
    assert_eq!(au.voices[0].out, audio(b));
}
