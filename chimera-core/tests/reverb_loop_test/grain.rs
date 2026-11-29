// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ── GRAIN (ADR 0095, ROOM as built: GRAIN) ──

/// ROOM at MIX 1 on MidiVerb II program 5's fitted knobs (SIZE, DECAY,
/// TONE, DIFFUSE, PRE-DLY, DAMP, LOOPS), SMEAR 0.
fn mv_room(k: [f32; 7]) -> ReverbParams {
    let mut p = params(1.0);
    (
        p.size, p.time, p.tone, p.diffuse, p.predelay, p.damping, p.shape,
    ) = (k[0], k[1], k[2], k[3], k[4], k[5], k[6]);
    p.smear = 0.0;
    p
}
const MV01: [f32; 7] = [0.42, 0.189, 0.036, 0.0, 0.0, 0.923, 0.0];
const MV05: [f32; 7] = [0.644, 0.718, 0.0, 0.0, 0.085, 0.426, 0.634];
const MV08: [f32; 7] = [0.615, 0.708, 0.91, 0.0, 0.085, 0.402, 0.796];

/// ROOM on `p` fed `input`, with GRAIN and without: (with, without), each
/// (l, r).
#[expect(
    clippy::type_complexity,
    reason = "a door's or test probe's signature, spelled once where it is used"
)]
fn with_and_without_grain(
    p: &ReverbParams,
    input: &dyn Fn(usize) -> f32,
    seconds: f32,
) -> ((Vec<f32>, Vec<f32>), (Vec<f32>, Vec<f32>)) {
    let pc = RefCell::new(*p);
    let on = fresh(p);
    let off = fresh(p);
    off.borrow_mut().room_mut().expect("ROOM").grain_off();
    let a = run(&mut bus(&on, &pc), &mut |i| input(i), seconds);
    let b = run(&mut bus(&off, &pc), &mut |i| input(i), seconds);
    (a, b)
}

/// The harness's noise burst as Chimera hears it: white at −18 dBFS RMS
/// for `burst` samples, then silence.
fn harness_burst(burst: usize) -> impl Fn(usize) -> f32 {
    // Uniform ±a has RMS a/√3.
    let a = 10f32.powf(-18.0 / 20.0) * 3f32.sqrt();
    let x: Vec<f32> = {
        let mut n = Noise(0x9e37_79b9);
        (0..burst).map(|_| a * n.next()).collect()
    };
    move |i| x.get(i).copied().unwrap_or(0.0)
}

fn mean_power(x: &[f32]) -> f64 {
    x.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / x.len() as f64
}

/// The grain alone, per side: the difference GRAIN makes. Nothing feeds it
/// back, so it is exactly the noise × the gate.
fn grain_of(a: &(Vec<f32>, Vec<f32>), b: &(Vec<f32>, Vec<f32>)) -> (Vec<f32>, Vec<f32>) {
    let d = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(p, q)| p - q).collect();
    (d(&a.0, &b.0), d(&a.1, &b.1))
}

/// Under a held send the gate stands open: each side carries the grain at
/// its level (`room::GRAIN`, for DECAY's RT60), within 1 dB. A short room
/// carries less.
#[test]
fn grain_carries_its_level() {
    for (k, short) in [(MV05, false), (MV01, true)] {
        let p = mv_room(k);
        let (on, off) = with_and_without_grain(&p, &harness_burst(SR as usize * 2), 2.0);
        let g = grain_of(&on, &off);
        let share = room::GRAIN.decay().share(knobs_120(&p).rt60_s);
        assert_eq!(share < 0.9, short, "DECAY's share {share}");
        let want = room::GRAIN.level().get() * share;
        for side in [&g.0, &g.1] {
            let lsb = mean_power(&side[SR as usize..]).sqrt() * 4096.0;
            assert!(
                (20.0 * (lsb / f64::from(want)).log10()).abs() < 1.0,
                "{lsb:.2} LSB13, want {want:.2}"
            );
        }
    }
}

/// After the harness's burst the grain-to-tail ratio follows the unit's
/// (the sizzle report's r/F, all bands): a fixed grain under a falling
/// tail, so the ratio climbs, a small room's furthest. The bands sit under
/// the report's: GRAIN's level is fitted on the notched burst at the A/B's
/// drive (ADR 0095), which drives the unit 3–4 dB harder than the plain
/// burst the r/F was read at, and the gate fades the grain sooner than
/// the unit's dead band takes its tail. Each window lies `GRAIN_UNDER_DB`
/// under to `GRAIN_OVER_DB` over the unit's, and climbs from the first.
#[test]
fn grain_to_tail_follows_the_unit() {
    let burst = SR as usize;
    /// A window after the burst, ms, and the unit's r/F there, dB.
    #[derive(Clone, Copy)]
    struct Window {
        from: f32,
        to: f32,
        unit_db: f64,
    }
    const fn w(from: f32, to: f32, unit_db: f64) -> Window {
        Window { from, to, unit_db }
    }
    struct Case {
        name: &'static str,
        knobs: [f32; 7],
        windows: [Window; 3],
    }
    const CASES: [Case; 3] = [
        Case {
            name: "p01",
            knobs: MV01,
            windows: [
                w(0.0, 50.0, -41.5),
                w(100.0, 200.0, -21.4),
                w(200.0, 400.0, -9.0),
            ],
        },
        Case {
            name: "p05",
            knobs: MV05,
            windows: [
                w(0.0, 50.0, -41.4),
                w(100.0, 200.0, -35.1),
                w(200.0, 400.0, -26.4),
            ],
        },
        Case {
            name: "p08",
            knobs: MV08,
            windows: [
                w(0.0, 50.0, -36.4),
                w(100.0, 200.0, -31.1),
                w(200.0, 400.0, -23.8),
            ],
        },
    ];
    for Case {
        name,
        knobs: k,
        windows,
    } in CASES
    {
        let (on, off) = with_and_without_grain(&mv_room(k), &harness_burst(burst), 2.0);
        let g = grain_of(&on, &off);
        let got = windows.map(
            |Window {
                 from: a,
                 to: b,
                 unit_db: want,
             }| {
                let w = burst + (a * MS as f32) as usize..burst + (b * MS as f32) as usize;
                let grain = mean_power(&g.0[w.clone()]) + mean_power(&g.1[w.clone()]);
                let tail = mean_power(&off.0[w.clone()]) + mean_power(&off.1[w.clone()]);
                let got = 10.0 * (grain / tail).log10();
                assert!(
                    got >= want - GRAIN_UNDER_DB && got <= want + GRAIN_OVER_DB,
                    "{name} {a}-{b} ms: grain/tail {got:.1} dB, the unit's {want:.1}"
                );
                got
            },
        );
        assert!(
            got[0] < got[1] && got[1] < got[2],
            "{name}: {got:?} doesn't climb"
        );
    }
}
/// How far under and over the unit's r/F the grain-to-tail ratio may sit.
const GRAIN_UNDER_DB: f64 = 9.0;
const GRAIN_OVER_DB: f64 = 2.0;

/// A fresh ROOM fed nothing returns exactly nothing: no hiss at idle.
#[test]
fn room_is_silent_at_idle() {
    let p = mv_room(MV05);
    let (rv, pc) = (fresh(&p), RefCell::new(p));
    let (l, r) = run(&mut bus(&rv, &pc), &mut |_| 0.0, 3.0);
    assert!(l.iter().chain(&r).all(|&s| s == 0.0), "hiss at idle");
}

/// Once the tail is gone the grain is too, exactly: where ROOM without
/// GRAIN reads zero, ROOM with it reads zero, and the envelope sits under
/// the gate's floor (so the gate, not underflow, shuts it).
#[test]
fn no_grain_without_a_tail() {
    let p = mv_room(MV05);
    let (on, off) = with_and_without_grain(&p, &harness_burst(SR as usize / 2), 4.0);
    let last = SR as usize / 2;
    let quiet = |x: &[f32]| x[x.len() - last..].iter().all(|&s| s == 0.0);
    assert!(quiet(&off.0) && quiet(&off.1), "the tail outlasts the test");
    assert!(quiet(&on.0) && quiet(&on.1), "grain after the tail");
    // Block by block: once the tail has been exact zeros for two blocks
    // (so the envelope only falls) and the envelope is under the floor
    // but not yet nothing, the grain is exactly none: the floor, not
    // underflow, shuts the gate.
    let (on, off) = (fresh(&p), fresh(&p));
    off.borrow_mut().room_mut().expect("ROOM").grain_off();
    let x = harness_burst(SR as usize / 2);
    let floor = room::GRAIN.gate().floor().get();
    let (mut under, mut silent) = (0, 0);
    for b in 0..blocks(4.0) {
        let send: Blk = core::array::from_fn(|i| x(b * BLOCK_SIZE + i));
        let env = on.borrow().room().expect("ROOM").grain_env();
        let (a, z) = (
            tick(&mut on.borrow_mut(), &send, &p),
            tick(&mut off.borrow_mut(), &send, &p),
        );
        if silent >= 2 && env < floor && env > 0.01 * floor {
            under += 1;
            assert!(a == z, "grain with the envelope {env} under the floor");
        }
        let zero = z.0.iter().chain(&z.1).all(|&v| v == 0.0);
        silent = if zero { silent + 1 } else { 0 };
    }
    assert!(under > 10, "{under} blocks under the floor");
}

/// GRAIN's level eases when DECAY moves, as every knob does: under a held
/// send (the gate open), DECAY 1 → 0 takes the level to half (the DECAY
/// law), over the 20 ms ease, not in a block. The same draws with DECAY
/// held are the reference: their ratio is the level's.
#[test]
fn grain_level_eases_with_decay() {
    let mut p = mv_room(MV05);
    p.time = 1.0;
    let x = harness_burst(SR as usize * 2);
    let (on, off) = (fresh(&p), fresh(&p));
    let (on_h, off_h) = (fresh(&p), fresh(&p));
    for rv in [&off, &off_h] {
        rv.borrow_mut().room_mut().expect("ROOM").grain_off();
    }
    let at = blocks(1.0);
    let mut ratio = Vec::new();
    for b in 0..blocks(1.5) {
        let send: Blk = core::array::from_fn(|i| x(b * BLOCK_SIZE + i));
        let q = ReverbParams {
            time: if b >= at { 0.0 } else { 1.0 },
            ..p
        };
        let g = |a: (Blk, Blk), z: (Blk, Blk)| -> f64 {
            a.0.iter()
                .zip(&z.0)
                .map(|(u, v)| f64::from(u - v).powi(2))
                .sum()
        };
        let moved = g(
            tick(&mut on.borrow_mut(), &send, &q),
            tick(&mut off.borrow_mut(), &send, &q),
        );
        let held = g(
            tick(&mut on_h.borrow_mut(), &send, &p),
            tick(&mut off_h.borrow_mut(), &send, &p),
        );
        if b >= at {
            ratio.push((moved / held).sqrt());
        }
    }
    assert!(
        ratio[0] > 0.9,
        "the level steps: {:.3} in the first block",
        ratio[0]
    );
    let last = ratio[ratio.len() - 1];
    assert!((last - 0.5).abs() < 0.05, "settles at {last:.3}, want 0.5");
}

/// Every fresh ROOM draws the same grain (goldens reproduce), and it is
/// there to draw.
#[test]
fn grain_is_deterministic() {
    let p = mv_room(MV05);
    let x = harness_burst(SR as usize / 2);
    let (a, off) = with_and_without_grain(&p, &x, 1.5);
    let (b, _) = with_and_without_grain(&p, &x, 1.5);
    let bits = |v: &[f32]| v.iter().map(|s| s.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&a.0), bits(&b.0));
    assert_eq!(bits(&a.1), bits(&b.1));
    assert_ne!(bits(&a.0), bits(&off.0), "no grain drawn");
}

/// ROOM's TAIL draws a pre-delay gap, then the fall (spec § Glyph).
#[test]
fn room_tail_draws_its_predelay_gap() {
    use chimera_core::ui::glyph::tail_shape;
    let mut p = params(0.5);
    p.predelay = 0.0;
    let open = tail_shape(ReverbType::Room, &knobs_120(&p));
    p.predelay = 1.0;
    let gap = tail_shape(ReverbType::Room, &knobs_120(&p));
    // 1.5 s over 60 columns: 50 ms is the first two.
    assert!(gap[..2].iter().all(|&c| c == 0) && open[0] > 0, "{gap:?}");
    assert!(gap[2] > 0);
}
