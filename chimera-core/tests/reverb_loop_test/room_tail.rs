// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use chimera_hal::SAMPLE_RATE;

const DELAY_MS: [[f32; 2]; 4] = [[37.1, 57.5], [59.4, 42.3], [52.7, 41.9], [41.5, 43.6]];
const AP_MS: [[f32; 2]; 4] = [[29.0, 13.3], [28.9, 18.4], [30.4, 16.3], [27.1, 14.2]];

#[test]
fn room_layout_matches_adr_0095() {
    assert_eq!(room::DIFFUSER, DIFFUSER_MS.map(n24));
    assert_eq!(room::AP, AP_MS.map(|l| l.map(n24)));
    assert_eq!(room::DELAY, DELAY_MS.map(|l| l.map(n24)));
    assert_eq!(room::PRE, 1_200, "PRE-DLY's 50 ms");
    for (size, k) in [(0.0, 0.4f32), (1.0, 1.0)] {
        let mut p = params(1.0);
        p.size = size;
        let (e, _) = engine(&p);
        let want = DELAY_MS.map(|l| l.map(|ms| (ms * 24.0 * k).round() as u16));
        assert_eq!(e.delays(), want, "k {k}");
        let mut flat = want.as_flattened().to_vec();
        flat.sort();
        flat.dedup();
        assert_eq!(flat.len(), 8, "k {k}: delays not distinct");
        let (taps, to) = e.taps();
        assert_eq!(taps, to, "landed");
        for side in 0..2 {
            for j in 0..8 {
                let line = want[j / 2][j % 2];
                let t = taps[side][j];
                let tap = if side == 1 && j == 0 {
                    n24(TAP_MS[1][0]) as u16
                } else {
                    (TAP_MS[side][j] * 24.0 * k).round() as u16
                };
                // A tap scales with its line's rounded length: within a
                // sample of × k.
                assert!(
                    t.abs_diff(tap) <= (k < 1.0) as u16,
                    "k {k}: side {side} tap {j}: {t}, want {tap}"
                );
                assert!((2..=line).contains(&t), "k {k}: tap {t} past line {line}");
            }
        }
    }
    // Each line: its length, 2 slots, and a block's guard (`room::GUARD`).
    assert_eq!(room::GUARD, HALF);
    let slots = |ms: f32| n24(ms) + 2 + HALF;
    let i16s = slots(50.0)
        + DELAY_MS
            .as_flattened()
            .iter()
            .map(|&ms| slots(ms))
            .sum::<usize>();
    let f32s = DIFFUSER_MS
        .iter()
        .chain(AP_MS.as_flattened())
        .map(|&ms| slots(ms))
        .sum::<usize>();
    assert_eq!(room::SLOTS, i16s + i16s % 2);
    assert_eq!(room::FSLOTS, f32s);
    let used = room::SLOTS + 2 * room::FSLOTS;
    println!(
        "ROOM: {} i16 + {} f32 = {used} of {RING_LEN}",
        room::SLOTS,
        room::FSLOTS
    );
    assert!(used <= RING_LEN);
}

#[test]
fn reflection_preserves_energy_at_every_loops() {
    let trip = |l: usize| room::DELAY[l].iter().chain(&room::AP[l]).sum::<usize>();
    for deg in [0.0, 30.0, 60.0, 90.0] {
        let (c, s) = room::coupling(deg);
        let (c64, s64) = (c as f64, s as f64);
        // H·H = I: a reflection is its own inverse.
        let hh = [
            [c64 * c64 + s64 * s64, c64 * s64 - s64 * c64],
            [s64 * c64 - c64 * s64, s64 * s64 + c64 * c64],
        ];
        for (i, row) in hh.iter().enumerate() {
            for (j, &x) in row.iter().enumerate() {
                let id = (i == j) as u8 as f64;
                assert!((x - id).abs() <= 1e-7, "{deg}°: H·H[{i}][{j}] = {x}");
            }
        }
        // Each pair's two lossless loops (gains 1, dampers open) of their
        // SIZE-1 trips, re-entering through the engine's own `reflect` in
        // f32: their stored energy holds over 10 round trips.
        for (a, b) in [(0, 1), (2, 3)] {
            let mut n = Noise(7);
            let mut lines: [Vec<f32>; 2] = [a, b].map(|l| (0..trip(l)).map(|_| n.next()).collect());
            let energy = |x: &[Vec<f32>; 2]| {
                x.iter()
                    .flatten()
                    .map(|&v| v as f64 * v as f64)
                    .sum::<f64>()
            };
            let e0 = energy(&lines);
            let mut at = [0usize; 2];
            let (ta, tb) = (trip(a), trip(b));
            for _ in 0..10 * ta.max(tb) {
                (lines[0][at[0]], lines[1][at[1]]) =
                    room::reflect(c, s, lines[0][at[0]], lines[1][at[1]]);
                at = [(at[0] + 1) % ta, (at[1] + 1) % tb];
            }
            let drift = energy(&lines) / e0 - 1.0;
            assert!(
                drift.abs() <= 1e-6,
                "{deg}° ({a}, {b}): energy drifts {drift}"
            );
        }
    }
}

/// Each block, which loops' stage lines hold anything: an impulse into
/// loop A alone (diffuser bypassed, stage allpasses at g 0, so it travels
/// as a pulse) at LOOPS `loops`, 0.6 s.
fn loops_holding(loops: f32) -> Vec<[bool; 4]> {
    let mut p = params(1.0);
    (p.shape, p.predelay, p.damping, p.time, p.size) = (loops, 0.0, 0.0, 1.0, 1.0);
    let (mut e, mut arena) = engine(&p);
    e.probe_loop(0);
    let k = knobs_120(&p);
    let (mut l, mut r) = ([0.0f32; HALF], [0.0; HALF]);
    (0..(0.6 * (SAMPLE_RATE / 2) as f32) as usize / HALF)
        .map(|b| {
            let u: [f32; HALF] = core::array::from_fn(|i| (b == 0 && i == 0) as u8 as f32);
            e.run(&mut arena, &u, &k, &mut l, &mut r);
            let (h, lines) = (e.head(), arena.lines());
            core::array::from_fn(|lp| {
                (0..2).any(|s| Room::line(lp, s).any(|i| lines[(h + i) % room::SLOTS] != 0))
            })
        })
        .collect()
}

/// LOOPS 0 (θ 0) keeps four loops: what enters A never reaches B. LOOPS 1
/// (θ 90°) makes (A, B) one loop of four stages: A's output re-enters B
/// alone, so A's lines are silent while the pulse crosses B, every second
/// trip. C and D hear nothing either way.
#[test]
fn loops_0_keeps_four_loops_and_90_makes_two() {
    let four = loops_holding(0.0);
    assert!(
        four.iter().all(|h| !h[1] && !h[2] && !h[3]),
        "θ 0: B, C or D heard A"
    );
    // A's lines hold the pulse but while it crosses A's own allpasses.
    assert!(
        four[four.len() / 2..].iter().any(|h| h[0]),
        "θ 0: A rings on"
    );
    let two = loops_holding(1.0);
    assert!(two.iter().all(|h| !h[2] && !h[3]), "θ 90°: C or D heard A");
    let only = |a: bool, b: bool| two.iter().filter(|h| h[0] == a && h[1] == b).count();
    let (a_only, b_only, both) = (only(true, false), only(false, true), only(true, true));
    println!("θ 90°: A alone {a_only} blocks, B alone {b_only}, both {both}");
    assert!(b_only >= 100, "θ 90°: B never holds the pulse alone");
    assert!(
        a_only >= 100 && both <= a_only / 10,
        "θ 90°: A not silent through B's trips"
    );
    // The pulse comes back to A after B's trip: A holds it again late.
    let first_b = two.iter().position(|h| h[1]).unwrap();
    let back = two[first_b..].iter().position(|h| h[0] && !h[1]);
    assert!(back.is_some(), "θ 90°: never back to A");
}

/// SIZE 0 → 1: each tap's read moves only in its own line's crossfade,
/// by at most 120 samples; R's first tap stays at 12 samples (0.51 ms).
#[test]
fn taps_move_with_their_lines() {
    let mut p = params(1.0);
    (p.size, p.predelay) = (0.0, 0.0);
    let (mut e, mut arena) = engine(&p);
    p.size = 1.0;
    let k = knobs_120(&p);
    let (u, mut l, mut r) = ([0.0f32; HALF], [0.0; HALF], [0.0; HALF]);
    let mut moved = [[false; 8]; 2];
    for _ in 0..2_000 {
        e.run(&mut arena, &u, &k, &mut l, &mut r);
        let (from, to) = e.taps();
        let lines = e.crossfade().map(|(a, b, _)| (a, b));
        for side in 0..2 {
            for j in 0..8 {
                let (f, t) = (from[side][j], to[side][j]);
                let line_moves = lines.is_some_and(|(a, b)| a[j / 2][j % 2] != b[j / 2][j % 2]);
                if side == 1 && j == 0 {
                    assert_eq!((f, t), (12, 12), "R's first tap moved");
                } else if line_moves {
                    assert!(f != t && f.abs_diff(t) <= 120, "{side} {j}: {f} → {t}");
                    moved[side][j] = true;
                } else {
                    assert_eq!(f, t, "{side} {j}: tap moves without its line");
                }
            }
        }
        if !e.moving() {
            let want: [[u16; 8]; 2] = core::array::from_fn(|s| {
                core::array::from_fn(|j| {
                    if s == 1 && j == 0 {
                        12
                    } else {
                        n24(TAP_MS[s][j]) as u16
                    }
                })
            });
            assert_eq!(from, want, "landed taps");
            assert_eq!(moved.as_flattened().iter().filter(|&&m| m).count(), 15);
            return;
        }
    }
    panic!("never landed");
}

/// The return's first sample within −20 dB of its peak, ms after a click.
fn first_arrival_ms(p: &ReverbParams) -> f32 {
    let (rv, pc) = (fresh(p), RefCell::new(*p));
    let lead = blocks(0.5) * BLOCK_SIZE;
    let (l, r) = run(&mut bus(&rv, &pc), &mut |i| (i == lead) as u8 as f32, 0.8);
    let m: Vec<f32> = l[lead..]
        .iter()
        .zip(&r[lead..])
        .map(|(a, b)| 0.5 * (a + b))
        .collect();
    let peak = m.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    m.iter().position(|x| x.abs() >= 0.1 * peak).unwrap() as f32 * 1000.0 / SR as f32
}

/// The bus's half-bands, 17 samples each way at 48 kHz: ahead of every
/// TYPE alike.
const HALF_BANDS_MS: f32 = 34.0 / 48.0;

/// PRE-DLY 0: ROOM's own first arrival, R's fixed 0.51 ms tap past the
/// diffuser, is under 1 ms at every SIZE (Task 9's ROOM: 2.9 ms on the
/// bus).
#[test]
fn room_first_arrival_is_under_a_millisecond() {
    let mut p = params(1.0);
    p.predelay = 0.0;
    for size in [0.0, 0.5, 1.0] {
        p.size = size;
        let t = first_arrival_ms(&p) - HALF_BANDS_MS;
        println!("SIZE {size}: first arrival {t:.2} ms past the half-bands");
        assert!(t <= 1.0, "SIZE {size}: first arrival {t} ms");
    }
}

/// DECAY 0, ½ and 1 ring their 1 kHz octave 0.2, 0.63 and 2.0 s, ±10 %,
/// with DAMP open; no stage's gain passes 0.985 at any SIZE.
#[test]
fn room_rt60_tracks_decay_to_2_s() {
    let mut p = params(1.0);
    (p.damping, p.smear, p.size) = (0.0, 0.0, 0.5);
    for (decay, want) in [(0.0, 0.2), (0.5, 0.632), (1.0, 2.0)] {
        p.time = decay;
        let law = knobs_120(&p).rt60_s;
        assert!(
            (law / want - 1.0).abs() < 2e-3,
            "DECAY {decay}: the law {law}"
        );
        let rt = band_rt60(&p, 1_000.0);
        println!("DECAY {decay}: 1 kHz RT60 {rt:.3} s, target {want}");
        assert!(
            (rt / want - 1.0).abs() <= 0.1,
            "DECAY {decay}: {rt} s against {want}"
        );
    }
    // SIZE's ends: the stage allpasses' share of the trip (Φ's k term)
    // changes most there. (The gains' 0.985 cap is shared machinery and
    // never binds here: the longest stage at 2.0 s is under 0.75.)
    for (size, decay, want) in [
        (0.0, 0.5, 0.632),
        (0.0, 1.0, 2.0),
        (1.0, 0.5, 0.632),
        (1.0, 1.0, 2.0),
    ] {
        (p.size, p.time) = (size, decay);
        let rt = band_rt60(&p, 1_000.0);
        println!("SIZE {size} DECAY {decay}: 1 kHz RT60 {rt:.3} s, target {want}");
        assert!(
            (rt / want - 1.0).abs() <= 0.1,
            "SIZE {size} DECAY {decay}: {rt} s against {want}"
        );
    }
}

/// LOOPS and DIFFUSE up don't shorten DECAY 1's 1 kHz octave: it read 10-18 %
/// short at θ 90° and DIFFUSE 1 (private #373), now within 10 % of 2.0 s.
/// At DECAY ¼ the law already reads 9 % long with LOOPS at 0, and LOOPS up
/// may add 5 % at most there (the coupling is a fixed rate, ADR 0397).
#[test]
fn room_rt60_holds_at_high_loops_and_diffuse() {
    let mut room = params(1.0);
    (room.damping, room.smear, room.time) = (0.0, 0.0, 1.0);
    for (loops, diffuse, size) in [
        (1.0, 1.0, 0.0),
        (1.0, 1.0, 0.5),
        (1.0, 1.0, 1.0),
        (0.5, 1.0, 0.5),
        (1.0, 0.5, 0.0),
    ] {
        (room.shape, room.diffuse, room.size) = (loops, diffuse, size);
        let rt = band_rt60(&room, 1_000.0);
        println!("LOOPS {loops} DIFFUSE {diffuse} SIZE {size}: 1 kHz RT60 {rt:.3} s");
        assert!(
            (rt / 2.0 - 1.0).abs() <= 0.1,
            "LOOPS {loops} DIFFUSE {diffuse} SIZE {size}: {rt} s against 2.0"
        );
    }
    (room.diffuse, room.size, room.time) = (1.0, 0.5, 0.25);
    room.shape = 0.0;
    let uncoupled = band_rt60(&room, 1_000.0);
    room.shape = 1.0;
    let coupled = band_rt60(&room, 1_000.0);
    println!("DECAY 0.25: LOOPS 0 {uncoupled:.3} s, LOOPS 1 {coupled:.3} s");
    assert!(
        coupled <= 1.05 * uncoupled,
        "DECAY 0.25: LOOPS 1 reads {coupled} s against {uncoupled} at LOOPS 0"
    );
}

/// DAMP is in the loop: 1.5 kHz against 10 kHz shortens the 4 kHz octave
/// by 30 % or more and leaves 500 Hz within 5 %. TONE is at the input: 10
/// → 2.5 kHz pulls the tail's centroid down, its 1 kHz RT60 within 5 %.
#[test]
fn damp_darkens_the_loop_and_tone_the_input() {
    let mut p = params(1.0);
    (p.size, p.time, p.smear, p.tone, p.damping) = (1.0, 0.5, 0.0, 0.0, 0.0);
    let open = p;
    let dark = ReverbParams { damping: 1.0, ..p };
    // DAMP's top opens the dampers outright; its next step is a one-pole.
    let da = |damping: f32| engine(&ReverbParams { damping, ..p }).0.targets().1;
    assert_eq!(da(0.0), 1.0, "DAMP 0: the dampers open");
    assert!(da(0.01) < 1.0, "DAMP 0.01: {}", da(0.01));
    let (o4, d4) = (band_rt60(&open, 4_000.0), band_rt60(&dark, 4_000.0));
    let (o5, d5) = (band_rt60(&open, 500.0), band_rt60(&dark, 500.0));
    println!("DAMP 10 → 1.5 kHz: 4 kHz {o4:.3} → {d4:.3} s, 500 Hz {o5:.3} → {d5:.3} s");
    assert!(d4 <= 0.7 * o4, "4 kHz: {o4} → {d4}");
    assert!((d5 / o5 - 1.0).abs() <= 0.05, "500 Hz: {o5} → {d5}");
    // TONE's top opens the input filter, over the knob's last 5 % (no
    // cliff): open at 0, a one-pole from 0.05 on, rising monotonically.
    let ta = |tone: f32| engine(&ReverbParams { tone, ..p }).0.targets().0;
    assert_eq!(ta(0.0), 1.0, "TONE 0: the input open");
    let steps: Vec<f32> = [0.0, 0.01, 0.02, 0.03, 0.04, 0.05, 0.06].map(ta).to_vec();
    assert!(steps.windows(2).all(|w| w[1] < w[0]), "{steps:?}");
    assert!(
        steps.windows(2).all(|w| w[0] - w[1] < 0.03),
        "a cliff: {steps:?}"
    );
    let pole = 1.0 - (-core::f32::consts::TAU * 9_000.0 / (SAMPLE_RATE / 2) as f32).exp();
    assert!(
        ta(0.08) < pole + 0.01,
        "TONE 0.08: a one-pole, {}",
        ta(0.08)
    );
    let toned = ReverbParams { tone: 1.0, ..p };
    let tail = |q: &ReverbParams| {
        let (l, _) = noise_burst(q, 1.5);
        centroid_hz(&l[SR as usize / 2 + 20 * MS..])
    };
    let (bright, darker) = (tail(&open), tail(&toned));
    let (o1, t1) = (band_rt60(&open, 1_000.0), band_rt60(&toned, 1_000.0));
    println!("TONE 10 → 2.5 kHz: centroid {bright:.0} → {darker:.0} Hz, 1 kHz {o1:.3} → {t1:.3} s");
    assert!(darker < 0.8 * bright, "centroid {bright} → {darker}");
    assert!((t1 / o1 - 1.0).abs() <= 0.05, "1 kHz: {o1} → {t1}");
}

/// The cached targets follow every move: DECAY, TONE, DAMP, LOOPS, then
/// SIZE turned mid-run; once the lengths land they equal a fresh engine's
/// primed at the final knobs.
#[test]
fn room_targets_follow_decay_tone_and_size() {
    let mut p = params(1.0);
    let (mut e, mut arena) = engine(&p);
    let (u, mut l, mut r) = ([0.0f32; HALF], [0.0; HALF], [0.0; HALF]);
    for b in 0..1_200 {
        match b {
            10 => p.time = 1.0,
            20 => p.tone = 0.9,
            25 => p.damping = 0.8,
            28 => p.shape = 0.7,
            30 => p.size = 1.0,
            _ => {}
        }
        e.run(&mut arena, &u, &knobs_120(&p), &mut l, &mut r);
    }
    assert!(!e.moving(), "the move lands");
    let (fresh, _) = engine(&p);
    assert_eq!(e.delays(), fresh.delays());
    assert_eq!(e.targets(), fresh.targets(), "targets stale");
}

/// SIZE and PRE-DLY 0 → 1: each crossfade moves one stage delay of each
/// loop by at most 120 samples, every loop still moving in the same one.
#[test]
fn round_trip_moves_at_most_5_ms_per_crossfade() {
    let mut p = params(1.0);
    (p.size, p.predelay) = (0.0, 0.0);
    let (mut e, mut arena) = engine(&p);
    let trip = |d: [[u16; 2]; 4], l: usize| d[l].iter().map(|&x| x as i32).sum::<i32>();
    let k0 = e.delays();
    (p.size, p.predelay) = (1.0, 1.0);
    let k = knobs_120(&p);
    let (u, mut l, mut r) = ([0.0f32; HALF], [0.0; HALF], [0.0; HALF]);
    // Each delay steps ⌈its move / 120⌉ times, one a loop a crossfade.
    let need = (0..4)
        .map(|l| {
            (0..2)
                .map(|s| (room::DELAY[l][s] - k0[l][s] as usize).div_ceil(120))
                .sum::<usize>()
        })
        .max()
        .unwrap();
    let mut crossfades = 0;
    let mut last = None;
    for b in 0..2_000 {
        e.run(&mut arena, &u, &k, &mut l, &mut r);
        if let Some((from, to, pre)) = e.crossfade() {
            if last != Some((from, to, pre)) {
                crossfades += 1;
                assert!(pre.0.abs_diff(pre.1) <= 120, "block {b}: PRE {pre:?}");
                for l in 0..4 {
                    let d = (trip(to, l) - trip(from, l)).abs();
                    assert!(d <= 120, "block {b}: loop {l} moves {d}");
                    let moved = (0..2).filter(|&s| from[l][s] != to[l][s]).count();
                    let left = (0..2).any(|s| to[l][s] as usize != room::DELAY[l][s]);
                    assert!(moved <= 1, "block {b}: loop {l} moves {moved} delays");
                    // Every loop moves while it has a way to go.
                    assert!(moved == 1 || !left, "block {b}: loop {l} waits");
                }
            }
            last = Some((from, to, pre));
        } else if e.delays() == room::DELAY.map(|l| l.map(|x| x as u16))
            && e.predelay() == room::PRE as u16
        {
            println!("{crossfades} crossfades (need {need}); landed at block {b}");
            assert_eq!(crossfades, need);
            return;
        }
    }
    panic!("never landed");
}

/// The meter reads a known decay: white noise for 1 s, then falling 60 dB
/// in `rt60` s, four seeds, through `band_rt60`'s own estimator (ADR 0397).
fn known_decay_rt60(rt60: f32) -> f32 {
    let cut = SR as usize;
    let runs: Vec<(Vec<f32>, Vec<f32>)> = (0u32..4)
        .map(|seed| {
            let channel = |salt| {
                let mut noise = Noise(0x1234 + seed * 2 + salt);
                (0..cut + (2.0 * rt60 * SR as f32) as usize)
                    .map(|idx| {
                        let secs = idx.saturating_sub(cut) as f32 / SR as f32;
                        0.25 * noise.next() * 10f32.powf(-3.0 * secs / rt60)
                    })
                    .collect::<Vec<f32>>()
            };
            (channel(0), channel(1))
        })
        .collect();
    octave_rt60(&runs, cut, 1_000.0)
}

#[test]
fn the_rt60_meter_reads_a_known_decay() {
    for rt60 in [1.0, 2.0, 4.0] {
        let read = known_decay_rt60(rt60);
        println!("known {rt60} s: read {read:.3} s");
        assert!(
            (read / rt60 - 1.0).abs() <= 0.015,
            "{read} s against a known {rt60} s"
        );
    }
}
