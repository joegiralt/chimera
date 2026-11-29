// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// SYNC EXT: the DAW's Start plays ORBIT, from bar 0, with no B6, also
/// right after its own Stop; B6 still stops it locally.
#[test]
fn ext_start_plays_without_b6_after_a_stop() {
    let steps = ring_steps([4, 3, 5, 7, 16]);
    let mut r = rig(steps, Pct::clamped(50), Bpm::clamped(120));
    assert_eq!(r.sync, SyncMode::Ext, "EXT is the default");
    for round in 0..2 {
        r.rt(0, RealTime::Start);
        r.block();
        assert!(r.view().running, "round {round}: Start plays ORBIT");
        assert_eq!(r.view().pos, Position::ZERO, "round {round}: from bar 0");
        let mut feed = clock_from(&r, 2 * 96, 120.0);
        let mut fired = Fired::new();
        while !feed.done() {
            feed.feed(&mut r, 0);
            step(&mut r, steps, &mut fired);
        }
        assert_eq!(
            each_once(&fired, steps),
            [8, 6, 10, 14, 32],
            "round {round}"
        );
        r.rt(0, RealTime::Stop);
        r.block();
        assert!(!r.view().running, "round {round}: Stop stops");
        r.run(20);
        assert!(!r.view().running);
    }
    // B6 stops what the DAW started.
    r.rt(0, RealTime::Start);
    let mut feed = clock_from(&r, 96, 120.0);
    for _ in 0..50 {
        feed.feed(&mut r, 0);
        r.block();
    }
    assert!(r.view().running);
    r.ui.play_stop();
    feed.feed(&mut r, 0);
    r.block();
    assert!(!r.view().running, "B6 stops ORBIT under the DAW");
    for _ in 0..50 {
        feed.feed(&mut r, 0);
        r.block();
        assert_eq!(ons(&r), 0);
    }
    assert!(r.stuck_notes().is_empty(), "{:?}", r.stuck_notes());
}

/// SYNC EXT: B6 and the DAW's Stop in one block both say stop. B6
/// toggles the transport as it was before the DAW's word, so ORBIT
/// stops and stays stopped, never restarted from bar 0.
#[test]
fn b6_and_daw_stop_in_one_block_stop() {
    let steps = ring_steps([4, 3, 5, 7, 16]);
    let mut r = rig(steps, Pct::clamped(50), Bpm::clamped(120));
    r.rt(0, RealTime::Start);
    let mut feed = clock_from(&r, 4 * 96, 120.0);
    for _ in 0..200 {
        feed.feed(&mut r, 0);
        r.block();
    }
    assert!(r.view().running);
    r.rt(0, RealTime::Stop);
    r.ui.play_stop();
    feed.feed(&mut r, 0);
    r.block();
    assert!(!r.view().running, "B6 + Stop: stopped");
    for _ in 0..100 {
        feed.feed(&mut r, 0);
        r.block();
        assert!(!r.view().running, "stays stopped");
        assert_eq!(ons(&r), 0);
    }
    assert!(r.stuck_notes().is_empty(), "{:?}", r.stuck_notes());
}

/// SYNC EXT: B6 and the DAW's Start in one block. B6 toggles the
/// transport as it was before the Start: a stopped ORBIT plays, a
/// playing one stops.
#[test]
fn b6_and_daw_start_in_one_block_toggle_the_transport_before() {
    let steps = ring_steps([4, 3, 5, 7, 16]);
    let mut r = rig(steps, Pct::clamped(50), Bpm::clamped(120));
    r.rt(0, RealTime::Start);
    r.ui.play_stop();
    let mut feed = clock_from(&r, 4 * 96, 120.0);
    r.block();
    assert!(r.view().running, "stopped, B6 + Start: plays");
    assert_eq!(r.view().pos, Position::ZERO, "from bar 0");
    for _ in 0..200 {
        feed.feed(&mut r, 0);
        r.block();
        assert!(r.view().running);
    }
    r.rt(0, RealTime::Start);
    r.ui.play_stop();
    feed.feed(&mut r, 0);
    r.block();
    assert!(!r.view().running, "playing, B6 + Start: stops");
    for _ in 0..100 {
        feed.feed(&mut r, 0);
        r.block();
        assert!(!r.view().running, "stays stopped");
        assert_eq!(ons(&r), 0);
    }
    assert!(r.stuck_notes().is_empty(), "{:?}", r.stuck_notes());
}

/// SYNC EXT: a project load is the player's newer act, so the DAW's
/// Start, Continue or Stop drained with it is dropped: the new project waits stopped
/// for the DAW's next Start (ADR 0080).
#[test]
fn a_load_drops_a_pending_daw_start() {
    let steps = ring_steps([4, 3, 5, 7, 16]);
    for rt in [RealTime::Start, RealTime::Continue, RealTime::Stop] {
        let mut r = rig(steps, Pct::clamped(50), Bpm::clamped(120));
        let mut feed = clock_from(&r, 4 * 96, 120.0);
        r.rt(0, rt);
        r.load();
        for _ in 0..100 {
            feed.feed(&mut r, 0);
            r.block();
            assert!(!r.view().running, "{rt:?} with a load: stopped");
            assert_eq!(ons(&r), 0);
        }
        r.rt(0, RealTime::Start);
        r.block();
        assert!(r.view().running, "the DAW's next Start plays");
        assert_eq!(r.view().pos, Position::ZERO);
        assert!(r.stuck_notes().is_empty(), "{:?}", r.stuck_notes());
    }
}

/// SYNC EXT: Continue plays on from where Stop left ORBIT, not bar 0.
#[test]
fn ext_continue_resumes() {
    let steps = ring_steps([4, 3, 5, 7, 16]);
    let mut r = rig(steps, Pct::clamped(50), Bpm::clamped(120));
    let mut fired = Fired::new();
    play_ticks(&mut r, steps, 1, &mut fired);
    // Half a bar more, then Stop.
    let mut feed = clock_from(&r, 48, 120.0);
    while !feed.done() {
        feed.feed(&mut r, 0);
        step(&mut r, steps, &mut fired);
    }
    r.rt(0, RealTime::Stop);
    r.block();
    let held = r.view().pos;
    assert!(!r.view().running);
    assert_eq!(held.bar, 1);
    r.run(100);
    assert_eq!(r.view().pos, held, "stopped, ORBIT stays put");
    r.rt(0, RealTime::Continue);
    r.block();
    assert!(r.view().running, "Continue plays ORBIT with no B6");
    assert!(r.view().pos >= held && units(r.view().pos) < units(held) + BAR / 96);
    let mut feed = clock_from(&r, 2 * 96, 120.0);
    while !feed.done() {
        feed.feed(&mut r, 0);
        step(&mut r, steps, &mut fired);
    }
    // Every step once from bar 0, through the Stop and on.
    let n = each_once(&fired, steps);
    for (i, k) in steps.map(Steps::get).into_iter().enumerate() {
        assert!(n[i] >= 3 * k as usize, "ring {}: {} ons", i + 1, n[i]);
    }
    assert!(r.stuck_notes().is_empty(), "{:?}", r.stuck_notes());
}

/// SYNC turned while ORBIT plays: never a jump back, never a stop, and the
/// new mode's clock takes over from where ORBIT is.
#[test]
fn switching_sync_while_playing() {
    let steps = ring_steps([4, 3, 5, 7, 16]);
    let mut r = rig(steps, Pct::clamped(50), Bpm::clamped(90));
    let mut fired = Fired::new();
    play_ticks(&mut r, steps, 1, &mut fired);
    let mut feed = clock_from(&r, 2000, 140.0);
    for _ in 0..50 {
        feed.feed(&mut r, 0);
        step(&mut r, steps, &mut fired);
    }
    assert_eq!(r.view().source, ClockSource::Midi);
    // EXT → INT: the internal 90 BPM carries on from the edge.
    r.sync = SyncMode::Int;
    let mut prev = r.view().pos;
    for _ in 0..400 {
        feed.feed(&mut r, 0);
        step(&mut r, steps, &mut fired);
        let v = r.view();
        assert!(v.running, "INT keeps ORBIT playing");
        assert_eq!(v.source, ClockSource::Internal);
        assert_eq!(v.bpm.get(), 90);
        assert!(v.pos >= prev, "never back");
        prev = v.pos;
    }
    // A Stop in INT is ignored, so EXT doesn't wake to it.
    r.rt(0, RealTime::Stop);
    r.block();
    assert!(r.view().running);
    // INT → EXT: the running clock leads again, on from the edge.
    r.sync = SyncMode::Ext;
    let mut led = false;
    for _ in 0..400 {
        feed.feed(&mut r, 0);
        step(&mut r, steps, &mut fired);
        let v = r.view();
        assert!(v.running, "EXT keeps ORBIT playing");
        assert!(v.pos >= prev, "never back");
        prev = v.pos;
        led |= v.source == ClockSource::Midi;
    }
    assert!(led, "the DAW's clock leads again");
    assert_eq!(r.view().source, ClockSource::Midi);
    assert!(
        r.view().bpm.get().abs_diff(140) <= 1,
        "{}",
        r.view().bpm.get()
    );
    each_once(&fired, steps);
    assert!(r.stuck_notes().is_empty(), "{:?}", r.stuck_notes());
}
