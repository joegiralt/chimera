// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn midi_stop_stays_stopped() {
    let steps = ring_steps([4, 3, 5, 7, 16]);
    let mut r = rig(steps, Pct::clamped(100), Bpm::clamped(120));
    r.play(true);
    r.block();
    let mut fired = Fired::new();
    play_ticks(&mut r, steps, 1, &mut fired);
    assert!(!fired.is_empty());
    r.rt(0, RealTime::Stop);
    r.block();
    assert!(
        r.sent.iter().all(|e| e.kind == OrbitKind::Off) && !r.sent.is_empty(),
        "Stop sends the held notes' offs: {:?}",
        r.sent
    );
    assert!(r.runner_pending().iter().all(Option::is_none));
    assert!(!r.view().running);
    // The clock goes on while stopped, as many DAWs send it.
    let start = r.blocks() as u64 * B;
    let mut feed = Ticks::new(
        ticks(start, 400, |_| 120.0)
            .iter()
            .map(|&t| t as u64)
            .collect(),
    );
    let pos = r.view().pos;
    for _ in 0..100 {
        feed.feed(&mut r, 0);
        r.block();
        assert!(
            r.sent.iter().all(|e| e.kind == OrbitKind::Off),
            "no ORBIT On after Stop: {:?}",
            r.sent
        );
        assert!(!r.view().running, "no B6, no start");
        assert_eq!(r.view().pos, pos, "a stopped clock doesn't move");
    }
    // B6 under the stopped DAW: ORBIT plays on its own clock, from bar 0.
    r.play(true);
    let mut n = 0;
    for _ in 0..100 {
        feed.feed(&mut r, 0);
        r.block();
        n += ons(&r);
        assert_eq!(r.view().source, ClockSource::Internal);
    }
    assert!(r.view().running && n > 0, "B6 plays ORBIT locally");
    assert!(r.stuck_notes().is_empty(), "{:?}", r.stuck_notes());
}

/// The DAW plays, B6 has stopped ORBIT: the clock runs on without it, and
/// B6 joins it in phase.
#[test]
fn b6_gates_orbit_under_an_external_clock() {
    let steps = ring_steps([4, 3, 5, 7, 16]);
    let mut r = rig(steps, Pct::clamped(50), Bpm::clamped(120));
    r.rt(0, RealTime::Start);
    r.block();
    assert!(r.view().running, "the DAW's Start plays ORBIT");
    r.ui.play_stop();
    r.block();
    assert!(!r.view().running, "B6 stops it");
    let start = r.blocks() as u64 * B + 20;
    let at: Vec<u64> = ticks(start, 8 * 96, |_| 120.0)
        .iter()
        .map(|&t| t as u64)
        .collect();
    let mut feed = Ticks::new(at);
    let mut fired = Fired::new();
    // B6 off: the clock runs, ORBIT is silent.
    while feed.sent() < 3 * 96 + 48 + 1 {
        feed.feed(&mut r, 0);
        step(&mut r, steps, &mut fired);
        assert!(r.sent.is_empty(), "silent until B6");
    }
    let at = r.view().pos;
    assert_eq!(at.bar, 3, "the clock ran while ORBIT was off");
    assert!(at.phase >= Phase::new(1 << 31));
    // B6 at bar 3.5: each ring joins at its next step, in phase.
    r.play(true);
    while !feed.done() {
        feed.feed(&mut r, 0);
        step(&mut r, steps, &mut fired);
        assert_eq!(
            units(r.view().pos) >> 32,
            (feed.sent() - 1) / 96,
            "the bar is the external clock's"
        );
    }
    for (i, &n) in steps.iter().enumerate() {
        let first = fired.iter().find(|f| f.0 == i).expect("ring plays");
        assert_eq!(
            (first.1, first.2),
            step_in(at, n),
            "ring {}: first On at the next step of bar 3",
            i + 1
        );
        let mine: Vec<_> = fired.iter().filter(|f| f.0 == i).collect();
        for w in mine.windows(2) {
            let next = if w[0].2 + 1 == n.get() {
                (w[0].1 + 1, 0)
            } else {
                (w[0].1, w[0].2 + 1)
            };
            assert_eq!((w[1].1, w[1].2), next, "ring {}: every step once", i + 1);
        }
    }
    assert!(r.view().running);
}
