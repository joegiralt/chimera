// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// SYNC INT (ADR 0080): ORBIT runs on its own clock whatever comes in.
/// Clock, Start, Continue and Stop move nothing.
#[test]
fn int_ignores_clock_and_transport() {
    let steps = ring_steps([4, 3, 5, 7, 16]);
    let mut r = rig(steps, Pct::clamped(50), Bpm::clamped(90));
    r.sync = SyncMode::Int;
    // Stopped: a DAW's Start and clock start nothing.
    r.rt(0, RealTime::Start);
    let mut feed = clock_from(&r, 400, 140.0);
    for _ in 0..100 {
        feed.feed(&mut r, 0);
        r.block();
        assert!(!r.view().running, "INT: Start doesn't play ORBIT");
        assert_eq!(ons(&r), 0);
    }
    // Playing on B6: the clock and every transport message are ignored.
    r.play(true);
    r.run(4);
    let mut prev = r.view().pos;
    let from = units(prev);
    let blocks = (SR as u64 / B) as usize;
    for i in 0..blocks {
        if i == 100 {
            r.rt(0, RealTime::Stop);
        }
        if i == 200 {
            r.rt(0, RealTime::Start);
        }
        if i == 300 {
            r.rt(0, RealTime::Continue);
        }
        feed.feed(&mut r, 0);
        r.block();
        let v = r.view();
        assert!(v.running, "INT: Stop doesn't stop ORBIT (block {i})");
        assert_eq!(v.source, ClockSource::Internal);
        assert_eq!(v.bpm.get(), 90);
        assert!(v.pos >= prev, "INT: Start doesn't send ORBIT back");
        prev = v.pos;
    }
    // A second at the internal 90 BPM is 3/8 of a bar.
    let moved = (units(r.view().pos) - from) as f64 / BAR as f64;
    assert!(
        (moved - 0.375).abs() < 0.01,
        "the internal BPM drives it: {moved}"
    );
    assert!(r.stuck_notes().is_empty(), "{:?}", r.stuck_notes());
}

/// The Live voices held, by note.
fn live_held(r: &OrbitRig) -> Vec<u8> {
    let slots = r.inst().allocator().slots();
    let origins = r.inst().origins();
    (0..slots.len())
        .filter(|&v| slots[v].held() && origins[v] == NoteOrigin::Live)
        .filter_map(|v| slots[v].note().map(|n| n.get()))
        .collect()
}

/// SYNC INT: a key played while clock and every transport message flood
/// in sounds, holds and releases as with nothing coming in.
#[test]
fn int_plays_live_notes_under_a_flood() {
    let steps = ring_steps([4, 3, 5, 7, 16]);
    let mut r = rig(steps, Pct::clamped(50), Bpm::clamped(90));
    r.sync = SyncMode::Int;
    let flood = [
        RealTime::Start,
        RealTime::Stop,
        RealTime::Continue,
        RealTime::Stop,
    ];
    let mut feed = clock_from(&r, 2000, 140.0);
    let mut flood_block = |r: &mut OrbitRig, i: usize| {
        for _ in 0..4 {
            r.rt(0, RealTime::Clock);
        }
        r.rt(0, flood[i % flood.len()]);
        feed.feed(r, 0);
        r.block();
    };
    for i in 0..20 {
        flood_block(&mut r, i);
    }
    r.key(0, 60, true);
    flood_block(&mut r, 20);
    assert_eq!(live_held(&r), [60], "the key sounds");
    for i in 21..200 {
        flood_block(&mut r, i);
        assert_eq!(live_held(&r), [60], "held through the flood (block {i})");
        assert!(!r.view().running, "INT: nothing starts ORBIT");
    }
    r.key(0, 60, false);
    flood_block(&mut r, 200);
    assert!(live_held(&r).is_empty(), "the key releases");
    assert!(r.stuck_notes().is_empty(), "{:?}", r.stuck_notes());
}
