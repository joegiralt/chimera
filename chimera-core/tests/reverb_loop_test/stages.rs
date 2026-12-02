// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use chimera_hal::SAMPLE_RATE;

/// Every tap reads its own stage line, at its own offset: an impulse into
/// one loop alone (stage allpasses at g 0, θ 0, dampers open, SIZE 1)
/// reaches each side's two taps on that loop's lines at the line's write
/// time plus the tap's offset.
#[test]
fn each_tap_reads_its_line_at_its_offset() {
    let mut p = params(1.0);
    (
        p.shape, p.predelay, p.damping, p.time, p.size, p.tone, p.smear,
    ) = (0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0);
    let k = knobs_120(&p);
    for lp in 0..4 {
        let (mut e, mut arena) = engine(&p);
        e.probe_loop(lp as u8);
        let (mut l, mut r) = ([0.0f32; HALF], [0.0; HALF]);
        let mut out = [Vec::new(), Vec::new()];
        for b in 0..6_000 / HALF {
            let u: [f32; HALF] = core::array::from_fn(|i| (b == 0 && i == 0) as u8 as f32);
            e.run(&mut arena, &u, &k, &mut l, &mut r);
            out[0].extend_from_slice(&l);
            out[1].extend_from_slice(&r);
        }
        // The send writes line (lp, 0) 2 samples on (PRE-DLY's floor);
        // stage 1's output, a delay and an allpass of g 0 on, line (lp, 1).
        let w0 = 2;
        let w1 = w0 + room::DELAY[lp][0] + room::AP[lp][0];
        let peak = out.iter().flatten().fold(0.0f32, |m, x| m.max(x.abs()));
        for side in 0..2 {
            for (s, w) in [(0, w0), (1, w1)] {
                let j = 2 * lp + s;
                let tap = if side == 1 && j == 0 {
                    12
                } else {
                    n24(TAP_MS[side][j])
                };
                let x = out[side][w + tap];
                assert!(
                    x.abs() >= 0.3 * peak,
                    "loop {lp} side {side} tap {j}: {x} at {} (peak {peak})",
                    w + tap
                );
            }
        }
    }
}

/// The diffuser is ADR 0095's five allpasses at g 0.75: before any loop
/// returns, R reads loop A's first line through its fixed 12-sample tap,
/// so its first 100 samples are ¾ of the diffused send, 14 samples late
/// (PRE-DLY's 2 and the tap's 12), within the lines' rounding.
#[test]
fn the_diffuser_is_five_allpasses() {
    let mut p = params(1.0);
    // TONE under its open top: a one-pole that spreads the impulse.
    (p.predelay, p.tone, p.size) = (0.0, 0.1, 0.0);
    let k = knobs_120(&p);
    let (mut e, mut arena) = engine(&p);
    // The structure alone: GRAIN rides on the return.
    e.grain_off();
    let (mut l, mut r) = ([0.0f32; HALF], [0.0; HALF]);
    let mut got = Vec::new();
    for b in 0..4 {
        let u: [f32; HALF] = core::array::from_fn(|i| (b == 0 && i == 0) as u8 as f32);
        e.run(&mut arena, &u, &k, &mut l, &mut r);
        got.extend_from_slice(&r);
    }
    // The model: TONE's one-pole, PRE-DLY's rounding store, then five
    // allpasses (v = x − g·z, y = z + g·v).
    let a =
        1.0 - (-std::f64::consts::TAU * f64::from(k.tone_hz) / f64::from(SAMPLE_RATE / 2)).exp();
    let (mut tone, mut lines): (f64, Vec<Vec<f64>>) = (
        0.0,
        DIFFUSER_MS.iter().map(|&ms| vec![0.0; n24(ms)]).collect(),
    );
    let mut want = vec![0.0f64; got.len()];
    for t in 0..got.len() - 14 {
        tone += a * ((t == 0) as u8 as f64 * 8_192.0 - tone);
        let mut x = tone.round();
        for line in &mut lines {
            let m = line.len();
            let z = line[t % m];
            let v = x - 0.75 * z;
            line[t % m] = v;
            x = z + 0.75 * v;
        }
        want[t + 14] = 0.75 * x.round();
    }
    for t in 0..100 {
        assert!(
            (got[t] as f64 - want[t]).abs() <= 1.0,
            "sample {t}: {} against {}",
            got[t],
            want[t]
        );
    }
    assert!(want[14..100].iter().filter(|x| x.abs() > 1.0).count() > 20);
}

/// The return through a SIZE move: each moving tap blends its two reads
/// across the crossfade, so a held tone's return steps at most twice as
/// far as at a held SIZE. A tap snapping to its new read steps by up to the
/// tone's swing over 120 samples.
#[test]
fn taps_blend_through_a_size_move() {
    let steps = |moving: bool| {
        let mut p = params(1.0);
        (p.size, p.smear, p.time, p.predelay) = (0.0, 0.0, 0.5, 0.0);
        let (mut e, mut arena) = engine(&p);
        let (mut l, mut r) = ([0.0f32; HALF], [0.0; HALF]);
        let mut most = 0.0f32;
        let mut prev = (0.0f32, 0.0f32);
        for b in 0..1_500 {
            if b == 500 && moving {
                p.size = 1.0;
            }
            let k = knobs_120(&p);
            let u: [f32; HALF] = core::array::from_fn(|i| {
                (std::f32::consts::TAU * 150.0 * (b * HALF + i) as f32 / (SAMPLE_RATE / 2) as f32)
                    .sin()
                    * 0.25
            });
            e.run(&mut arena, &u, &k, &mut l, &mut r);
            for i in 0..HALF {
                if b >= 500 {
                    most = most.max((l[i] - prev.0).abs()).max((r[i] - prev.1).abs());
                }
                prev = (l[i], r[i]);
            }
        }
        most
    };
    let (held, moved) = (steps(false), steps(true));
    println!("largest step: {moved:.1} moving, {held:.1} held");
    // The move itself colours the loops (1.45× here); a snapping tap
    // reads 35×.
    assert!(
        moved <= 2.0 * held,
        "a SIZE move steps {moved}, held {held}"
    );
}

/// An impulse into each loop alone (stage allpasses at g 0, θ 0) reaches
/// its second line exactly a stage delay and a stage allpass after its
/// first, and its first line again a second stage later, at SIZE 0 and 1:
/// L's tap on each line reads the pulse there, and nothing a sample early.
/// The lengths are the engine's own, which `room_layout_matches_adr_0095`
/// pins to ADR 0095.
#[test]
fn a_stage_is_its_delay_and_its_allpass_exactly() {
    for size in [0.0, 1.0] {
        let mut p = params(1.0);
        (
            p.shape, p.predelay, p.damping, p.time, p.size, p.tone, p.smear,
        ) = (0.0, 0.0, 0.0, 1.0, size, 0.0, 0.0);
        let k = knobs_120(&p);
        for lp in 0..4 {
            let (mut e, mut arena) = engine(&p);
            e.probe_loop(lp as u8);
            let (d, tap) = (e.delays()[lp], e.taps().0[0]);
            let (mut l, mut r) = ([0.0f32; HALF], [0.0; HALF]);
            let mut out = Vec::new();
            for b in 0..6_000 / HALF {
                let u: [f32; HALF] = core::array::from_fn(|i| (b == 0 && i == 0) as u8 as f32);
                e.run(&mut arena, &u, &k, &mut l, &mut r);
                out.extend_from_slice(&l);
            }
            // The send writes line 1 at 2 (PRE-DLY's floor); stage 1 writes
            // line 2 a delay and an allpass on; stage 2 line 1 again.
            let line2 = 2 + d[0] as usize + room::AP[lp][0];
            let back = line2 + d[1] as usize + room::AP[lp][1];
            let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            for (what, at) in [
                ("line 2", line2 + tap[2 * lp + 1] as usize),
                ("line 1, a trip on", back + tap[2 * lp] as usize),
            ] {
                assert!(
                    out[at].abs() >= 0.3 * peak,
                    "SIZE {size} loop {lp} {what}: {} at {at}",
                    out[at]
                );
                assert!(
                    out[at - 1].abs() <= 1e-3 * peak,
                    "SIZE {size} loop {lp} {what}: {} a sample early",
                    out[at - 1]
                );
            }
        }
    }
}
