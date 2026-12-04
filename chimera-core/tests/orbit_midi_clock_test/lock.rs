// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn start_waits_for_the_downbeat() {
    let steps = ring_steps([4, 3, 5, 7, 16]);
    let mut r = rig(steps, Pct::clamped(50), Bpm::clamped(120));
    r.play(true);
    r.run(40);
    assert!(r.view().running, "B6 under the internal clock plays");
    r.rt(0, RealTime::Start);
    r.block();
    assert!(
        r.sent.iter().all(|e| e.kind == OrbitKind::Off),
        "Start sends only the held notes' offs: {:?}",
        r.sent
    );
    assert!(r.runner_pending().iter().all(Option::is_none));
    for _ in 0..30 {
        r.block();
        assert!(r.sent.is_empty(), "no step before the first Clock");
        assert_eq!(r.view().pos, Position::ZERO, "the phase is held at 0");
        assert_eq!(r.view().source, ClockSource::Midi);
    }
    r.rt(0, RealTime::Clock);
    r.block();
    let ons: Vec<_> = r
        .sent
        .iter()
        .filter(|e| e.kind != OrbitKind::Off)
        .map(|e| e.ring)
        .collect();
    assert_eq!(
        ons,
        RingIdx::ALL,
        "every ring's step 0 is the first Clock's"
    );
    assert_eq!(r.view().pos.bar, 0);
}

/// Ticks of a 90 → 140 BPM ramp over `bars`, jittered ±1 ms from a seed:
/// `(ideal, arrival)`.
fn ramp(bars: u64, start: u64, seed: u32) -> (Vec<f64>, Vec<u64>) {
    let count = (bars * 96) as usize;
    let ideal = ticks(start, count, |i| 90.0 + 50.0 * i as f64 / count as f64);
    let mut rng = seed;
    let jitter = SR as f64 / 1000.0;
    let arrive = ideal
        .iter()
        .map(|&t| {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let j = ((rng >> 8) as f64 / (1u64 << 24) as f64 * 2.0 - 1.0) * jitter;
            (t + j).round() as u64
        })
        .collect();
    (ideal, arrive)
}

/// The sample `(bar, k)` of an `n`-step ring falls on, by the ticks' times.
fn when(times: &[f64], bar: u32, k: u8, n: Steps) -> f64 {
    let x = (bar as f64 + k as f64 / n.get() as f64) * 96.0;
    let j = x.floor() as usize;
    let f = x - j as f64;
    if f == 0.0 {
        times[j]
    } else {
        times[j] + f * (times[j + 1] - times[j])
    }
}

#[test]
fn clock_locks_to_midi() {
    const BARS: u64 = 4;
    let counts: Vec<u8> = (1..=32).collect();
    for (run, group) in counts.chunks(RINGS).enumerate() {
        let steps = ring_steps(core::array::from_fn(|i| group[i % group.len()]));
        let mut r = rig(steps, Pct::clamped(50), Bpm::clamped(120));
        r.play(true);
        r.block();
        r.rt(0, RealTime::Start);
        r.block();
        let start = r.blocks() as u64 * B + 300;
        let (ideal, arrive) = ramp(BARS, start, 0x5EED + run as u32);
        let mut feed = Ticks::new(arrive.clone());
        let mut fired = Fired::new();
        // The arrival time of the block each tick was drained in.
        let mut heard: Vec<u64> = Vec::new();
        while !feed.done() {
            let t = r.blocks() as u64 * B;
            for _ in 0..feed.feed(&mut r, 0) {
                heard.push(t);
            }
            let before = r.view().pos;
            step(&mut r, steps, &mut fired);
            let now = r.view().pos;
            assert!(now >= before, "run {run}: the phase moved back");
            if feed.sent() > 0 {
                assert!(
                    units(now) < tick_pos(feed.sent() + 1),
                    "run {run}, block {}: past tick {} unheard",
                    r.blocks(),
                    feed.sent() + 1
                );
            }
        }
        let n = each_once(&fired, steps);
        for (i, s) in steps.map(Steps::get).into_iter().enumerate() {
            assert!(
                n[i] as u64 >= (BARS - 1) * s as u64,
                "run {run}: ring {} fired {} of {s}-step bars",
                i + 1,
                n[i]
            );
        }
        // A step on a tick fires in the block that drains the tick. Every
        // step lands within ±1 block of its ideal time, give or take the
        // tick's own ±1 ms and the drain's block: ±2 blocks in all.
        //
        // A step between ticks is the estimator's: from the tick's arrival
        // at the tempo's rate. Against that it lands within ±1.5 blocks: a
        // half block from dating the drain, a half from the block it fires
        // in, a half for an average lagging the ramp. On average within a
        // third of a block; dated at the drain, a step is 0.6 late.
        let mut between = Vec::new();
        for &(i, bar, k, b) in &fired {
            let n = steps[i].get() as u64;
            let x = (bar as u64 * n + k as u64) * 96;
            let at = b as f64 * B as f64;
            if x.is_multiple_of(n) {
                assert_eq!(
                    b as u64 * B,
                    heard[(x / n) as usize],
                    "run {run}: ring {} ({n} steps) bar {bar} step {k} is on a tick",
                    i + 1
                );
            } else {
                let (j, f) = ((x / n) as usize, (x % n) as f64 / n as f64);
                let due = arrive[j] as f64 + f * (ideal[j + 1] - ideal[j]);
                let d = (at - due) / B as f64;
                assert!(
                    d.abs() <= 1.5,
                    "run {run}: ring {} ({n} steps) bar {bar} step {k}: {d:.2} blocks from its tick's arrival",
                    i + 1
                );
                between.push(d);
            }
            let d = (at - when(&ideal, bar, k, steps[i])) / B as f64;
            assert!(
                d.abs() <= 2.0,
                "run {run}: ring {} ({n} steps) bar {bar} step {k}: block {b} is {d:.2} blocks off",
                i + 1
            );
        }
        let mean = between.iter().sum::<f64>() / between.len() as f64;
        assert!(
            mean.abs() <= 0.35,
            "run {run}: steps between ticks {mean:.2} blocks off on average"
        );
    }
}

#[test]
fn max_tempo_32_steps_fits_events() {
    let steps = ring_steps([32; RINGS]);
    let mut r = rig(steps, Pct::clamped(100), Bpm::clamped(120));
    r.play(true);
    r.block();
    r.rt(0, RealTime::Start);
    r.block();
    let start = r.blocks() as u64 * B + 10;
    let mut at: Vec<u64> = ticks(start, 2 * 96, |_| MAX_BPM_EXT as f64)
        .iter()
        .map(|&t| t as u64)
        .collect();
    let burst = *at.last().unwrap() + 100;
    at.extend((0..50).map(|_| burst));
    at.extend(
        ticks(burst + 100, 4 * 96, |_| MAX_BPM_EXT as f64)
            .iter()
            .map(|&t| t as u64),
    );
    let mut feed = Ticks::new(at);
    let mut fired = Fired::new();
    let mut max_units = 0;
    // The ticks go through a real note queue, the burst too.
    const SRC: SourceId<1> = SourceId::new(0);
    let q: NoteSources<1> = NoteSources::new();
    let (mut producers, mut drain) = q.split().unwrap();
    let mut tx = producers.take(SRC).unwrap();
    while !feed.done() {
        for _ in 0..feed.due(r.blocks() as u64 * B) {
            assert!(tx.push(RealTime::Clock), "the queue holds the burst");
        }
        drain.drain(|s, e| match e {
            InEvent::Rt(rt) => {
                r.rt(s.index(), rt);
                Turn::Now
            }
            InEvent::Note(n) => panic!("only clock was sent: {n:?}"),
            InEvent::Bend(_) | InEvent::Sustain(_) | InEvent::Mode(_) | InEvent::Expr(_) => {
                panic!("only clock was sent")
            }
        });
        let before = r.view().pos;
        step(&mut r, steps, &mut fired);
        let d = units(r.view().pos) - units(before);
        max_units = max_units.max(d);
    }
    let n = each_once(&fired, steps);
    assert!(
        n.iter().all(|&k| k >= 5 * 32),
        "a burst is caught up, never skipped: {n:?}"
    );
    assert!(
        max_units < BAR / 32,
        "a window never spans a step: {max_units}"
    );
    assert!(r.stuck_notes().is_empty(), "{:?}", r.stuck_notes());
    assert_eq!(q.drops(), [0]);
}
