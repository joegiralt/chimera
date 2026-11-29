// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// 500 ms of silence, in samples.
const SILENT: u64 = SR as u64 / 2;

#[test]
fn clock_falls_back_after_500_ms() {
    let steps = ring_steps([4, 3, 5, 7, 16]);
    // Playing: the internal 90 BPM takes over from where MIDI left it.
    let mut r = rig(steps, Pct::clamped(50), Bpm::clamped(90));
    r.play(true);
    r.block();
    let mut fired = Fired::new();
    let heard = play_ticks(&mut r, steps, 2, &mut fired);
    let mut fell = None;
    let mut prev = r.view().pos;
    while r.blocks() as u64 * B <= heard + 2 * SILENT {
        let t = r.blocks() as u64 * B;
        step(&mut r, steps, &mut fired);
        let v = r.view();
        assert!(v.pos >= prev, "the fallback never moves the phase back");
        prev = v.pos;
        if fell.is_none() && v.source == ClockSource::Internal {
            fell = Some(t);
        }
        assert!(v.running, "the fallback keeps the transport");
    }
    let fell = fell.expect("the clock fell back");
    // Silence counts from the tick's arrival, taken as half a block before
    // the drain that heard it.
    let arrived = heard - B / 2;
    assert!(
        fell + 32 >= arrived + SILENT && fell + 32 < arrived + SILENT + B,
        "falls back at 500 ms: block {fell}, last tick {heard}"
    );
    assert_eq!(r.view().bpm.get(), 90);
    // A second of internal clock: 90 BPM is 3/8 of a bar.
    let from = units(r.view().pos);
    r.run((SR as u64 / B) as usize);
    let moved = (units(r.view().pos) - from) as f64 / BAR as f64;
    assert!(
        (moved - 0.375).abs() < 0.01,
        "the internal BPM drives it: {moved}"
    );
    each_once(&fired, steps);

    // Stopped by the DAW: the fallback starts nothing.
    let mut r = rig(steps, Pct::clamped(50), Bpm::clamped(90));
    let mut fired = Fired::new();
    let heard = play_ticks(&mut r, steps, 1, &mut fired);
    r.rt(0, RealTime::Stop);
    r.block();
    fired.clear();
    while r.blocks() as u64 * B <= heard + 2 * SILENT {
        step(&mut r, steps, &mut fired);
        assert!(!r.view().running, "a stopped transport stays stopped");
    }
    assert_eq!(r.view().source, ClockSource::Internal);
    assert!(fired.is_empty(), "{fired:?}");
}

#[test]
fn one_clock_leads() {
    let steps = ring_steps([4, 3, 5, 7, 16]);
    let mut r = rig(steps, Pct::clamped(50), Bpm::clamped(120));
    r.play(true);
    r.block();
    r.rt(0, RealTime::Start);
    r.block();
    let start = r.blocks() as u64 * B + 20;
    // The leader at 120 BPM for two bars, then silent.
    let lead: Vec<u64> = ticks(start, 192, |_| 120.0)
        .iter()
        .map(|&t| t as u64)
        .collect();
    let lead_end = *lead.last().unwrap();
    // The other at 100 BPM, from a bar in, with a Start of its own.
    let other: Vec<u64> = ticks(start + SR as u64 * 2, 1000, |_| 100.0)
        .iter()
        .map(|&t| t as u64)
        .collect();
    let (mut a, mut b) = (Ticks::new(lead), Ticks::new(other));
    let mut fired = Fired::new();
    let mut other_started = false;
    let mut took_over = None;
    while !b.done() {
        let t = r.blocks() as u64 * B;
        a.feed(&mut r, 0);
        if !other_started && b.sent() == 0 && b.at[0] <= t {
            r.rt(1, RealTime::Start);
            other_started = true;
        }
        b.feed(&mut r, 1);
        let before = r.view().pos;
        step(&mut r, steps, &mut fired);
        let v = r.view();
        assert!(
            v.pos >= before,
            "never moved back: the other's Start is ignored"
        );
        if t <= lead_end + SILENT - B {
            // The leader's clock only: never past its next tick, never reset.
            assert!(
                a.sent() == 0 && v.pos == Position::ZERO || units(v.pos) < tick_pos(a.sent() + 1),
                "block {}: past the leader's tick {}",
                r.blocks(),
                a.sent() + 1
            );
        } else if took_over.is_none() && v.source == ClockSource::Midi && v.pos > before {
            took_over = Some(t);
        }
        if b.sent() > 400 {
            break;
        }
    }
    let took = took_over.expect("the other source leads once the first is silent");
    assert!(took >= lead_end + SILENT - B, "{took} {lead_end}");
    // It leads at its own rate: 100 BPM measured.
    assert_eq!(r.view().source, ClockSource::Midi);
    assert!(
        r.view().bpm.get().abs_diff(100) <= 1,
        "the second clock's tempo: {}",
        r.view().bpm.get()
    );
    each_once(&fired, steps);
}

/// Stop, then the cable is pulled: the internal clock takes over, and B6
/// plays ORBIT on it. Nothing outside is left to wait for.
#[test]
fn stop_then_silence_b6_plays() {
    let steps = ring_steps([4, 3, 5, 7, 16]);
    let mut r = rig(steps, Pct::clamped(50), Bpm::clamped(120));
    r.play(true);
    r.block();
    let mut fired = Fired::new();
    let heard = play_ticks(&mut r, steps, 1, &mut fired);
    r.rt(0, RealTime::Stop);
    r.block();
    assert!(!r.view().running);
    while r.blocks() as u64 * B <= heard + 2 * SILENT {
        r.block();
        assert_eq!(ons(&r), 0, "stopped");
    }
    assert_eq!(r.view().source, ClockSource::Internal);
    r.play(true);
    let mut n = 0;
    for _ in 0..200 {
        r.block();
        n += ons(&r);
    }
    assert!(r.view().running);
    assert!(n > 0, "B6 plays on the internal clock");
}

/// One source's Stop, then another clocks with no Start: once the first is
/// silent, the second leads and moves, and B6 plays on it.
#[test]
fn new_leader_without_start_moves() {
    let steps = ring_steps([4, 3, 5, 7, 16]);
    let mut r = rig(steps, Pct::clamped(50), Bpm::clamped(120));
    r.play(true);
    r.block();
    let mut fired = Fired::new();
    let heard = play_ticks(&mut r, steps, 1, &mut fired);
    r.rt(0, RealTime::Stop);
    r.block();
    let start = r.blocks() as u64 * B;
    let mut other = Ticks::new(
        ticks(start, 400, |_| 120.0)
            .iter()
            .map(|&t| t as u64)
            .collect(),
    );
    let held = r.view().pos;
    while r.blocks() as u64 * B <= heard + SILENT - B {
        other.feed(&mut r, 1);
        r.block();
        assert_eq!(r.view().pos, held, "the first leader's Stop holds it");
    }
    for _ in 0..(SR as u64 / B) {
        other.feed(&mut r, 1);
        r.block();
    }
    assert_eq!(r.view().source, ClockSource::Midi);
    assert!(r.view().pos > held, "the new leader moves the clock");
    r.play(true);
    let mut n = 0;
    for _ in 0..200 {
        other.feed(&mut r, 1);
        r.block();
        n += ons(&r);
    }
    assert!(n > 0, "B6 plays on the new leader");
}
