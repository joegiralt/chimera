// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn room_settles_on_its_input_pitch() {
    let mut p = params(1.0);
    (p.time, p.smear, p.size, p.predelay) = (1.0, 0.0, 0.0, 0.0);
    let (rv, pc) = (fresh(&p), RefCell::new(p));
    let start = blocks(0.25);
    // SIZE and PRE-DLY in the same crossfades (§ Moving a length): a
    // sweep after a sweep would judge a tail 70 dB down, at its LSBs.
    let mut step = |b: usize| {
        if b == start {
            let mut p = pc.borrow_mut();
            (p.size, p.predelay) = (1.0, 1.0);
        }
        b >= start && rv.borrow().room().expect("ROOM runs").moving()
    };
    check_settles_on_pitch(&mut bus(&rv, &pc), &mut step, 0.2);
}

/// SMEAR's cap (ADR 0121) where ROOM keeps it: each loop's one smeared
/// allpass reads within [M − 2D, M], never under 2, and 2D is at most
/// 2.8 % of that loop's 2-stage round trip at every SIZE (θ 0's, the
/// shortest), however deep the offsets asked.
#[test]
fn room_smear_reads_stay_within_the_cap() {
    let mut p = params(1.0);
    (p.smear, p.rate) = (1.0, 1.0);
    for i in 0..=16 {
        p.size = i as f32 / 16.0;
        let k = knobs_120(&p);
        assert!(k.smear_ms <= 0.014 * k.length_ms + 1e-6, "SIZE {}", p.size);
        let (mut e, mut arena) = engine(&p);
        let (u, mut l, mut r) = ([0.0f32; HALF], [0.0; HALF], [0.0; HALF]);
        e.set_smear([(1e9, -1e9), (-5.0, 1e9), (1e9, 1e9), (0.0, 1e9)]);
        e.run(&mut arena, &u, &k, &mut l, &mut r);
        let held = e.smear();
        for (lp, &st) in room::SMEARED.iter().enumerate() {
            let trip: usize = e.delays()[lp].iter().map(|&d| d as usize).sum::<usize>()
                + room::AP[lp].iter().sum::<usize>();
            for x in [held[lp].0, held[lp].1] {
                assert!(
                    (0.0..=2.0 * 0.014 * trip as f32 + 1e-3).contains(&x),
                    "{x} of {trip}"
                );
                assert!(room::AP[lp][st] as f32 - x >= 2.0);
            }
            let e_share = held[lp].0.max(held[lp].1) / trip as f32;
            assert!(
                e_share <= 0.028 + 1e-6,
                "SIZE {}: loop {lp} E {e_share}",
                p.size
            );
        }
    }
    // Through a SIZE move the cap follows the shorter of each moving
    // delay's two lengths.
    p.size = 1.0;
    let (mut e, mut arena) = engine(&p);
    p.size = 0.0;
    let k = knobs_120(&p);
    let (u, mut l, mut r) = ([0.0f32; HALF], [0.0; HALF], [0.0; HALF]);
    let mut seen = 0;
    for _ in 0..400 {
        e.set_smear([(1e9, 1e9); 4]);
        e.run(&mut arena, &u, &k, &mut l, &mut r);
        let Some((from, to, _)) = e.crossfade() else {
            continue;
        };
        seen += 1;
        let held = e.smear();
        for lp in 0..4 {
            let trip: usize = (0..2)
                .map(|s| from[lp][s].min(to[lp][s]) as usize)
                .sum::<usize>()
                + room::AP[lp].iter().sum::<usize>();
            let top = 2.0 * 0.014 * trip as f32;
            assert!(
                held[lp].0 <= top + 1e-3 && held[lp].1 <= top + 1e-3,
                "loop {lp}: {:?} over {top}",
                held[lp]
            );
        }
    }
    assert!(seen > 100, "{seen} crossfading blocks");
}

/// SMEAR leaves a held tone's tail where it was: a 1 kHz sine's tail,
/// held long, has its spectral peak in two 4 s windows (1.5–5.5 s and
/// 5.5–9.5 s, above −60 dB); at SMEAR 1 and RATE 1 the peak hops between
/// them by no more than 25 cents beyond SMEAR 0's own hop, at SIZE 0.
#[test]
fn room_smear_does_not_move_the_tails_peak() {
    let hop = |smear: f32| {
        let mut p = params(1.0);
        (p.smear, p.rate, p.size) = (smear, 1.0, 0.0);
        let sine = tone(1_000.0, 0.25);
        let (l, _) = run(
            &mut smeared::<Room>(p),
            &mut |i| if i < SR as usize / 2 { sine(i) } else { 0.0 },
            9.5,
        );
        let at = |a: f32, b: f32| {
            settled_peak_hz(&l[(a * SR as f32) as usize..(b * SR as f32) as usize])
        };
        // Two 2 s windows while the tail stands well over the LSB: the
        // stage delays truncate under 3 LSB, so SIZE 0's tail is gone by 8 s.
        let (f1, f2) = (at(1.0, 3.0), at(3.0, 5.0));
        println!("SMEAR {smear}: {f1:.2} → {f2:.2} Hz");
        (1200.0 * (f2 / f1).log2()).abs()
    };
    let (still, moving) = (hop(0.0), hop(1.0));
    assert!(
        moving <= still + 25.0,
        "SMEAR 1 hops {moving} cents, SMEAR 0 {still}"
    );
}

/// ROOM at DECAY 1: noise for 2 s, SIZE from `from` to 1 from `start`
/// seconds, so the sweep lands as the noise ends or after; then the tail
/// from `LATE` after the noise to 6 s. `coarse` steps 50 ms a crossfade.
fn size_tail(from: f32, start: f32, coarse: u16) -> Vec<f32> {
    let mut p = params(1.0);
    // DIFFUSE 0.4 (g 0.55): at the starting 0.45 the 50 ms control's
    // slap passes the check, so it has no teeth there. SMEAR at ±0.09 ms
    // and RATE at 0.32 Hz, where the control was tuned (SMEAR 0.3 under
    // the old squared law, RATE 0.5; ADR 0121): at 0 its 50 ms slap
    // passes too.
    (p.time, p.size, p.diffuse) = (1.0, from, 0.4);
    (p.smear, p.rate) = (0.09 / 1.65, 0.384_31);
    let (rv, pc) = (fresh(&p), RefCell::new(p));
    if coarse > 0 {
        rv.borrow_mut()
            .room_mut()
            .expect("ROOM")
            .coarse_steps(coarse);
    }
    let mut n = Noise(0xface);
    let mut render = bus(&rv, &pc);
    let mut out = Vec::new();
    for b in 0..blocks(6.0) {
        if b == blocks(start) {
            pc.borrow_mut().size = 1.0;
        }
        let send = core::array::from_fn(|i| {
            if (b * BLOCK_SIZE + i) < 2 * SR as usize {
                0.25 * n.next()
            } else {
                0.0
            }
        });
        out.extend_from_slice(&render(&send).0);
    }
    out.split_off(2 * SR as usize + LATE)
}

/// Where a tail is judged from: once the longest tap (L's 38.1 ms, on
/// D2) has heard the send's end and the diffuser has rung down.
const LATE: usize = 100 * MS;

/// The 0 → 1 sweep from 1.4 s lands before the noise ends: the judged
/// tail is the settled one. And the check has teeth: 50 ms steps
/// (test-only), crossfading inside the judged tail from 2.1 s, slap.
#[test]
fn no_slap_after_a_size_sweep() {
    let still = size_tail(1.0, 1.4, 0);
    check_no_slap(&size_tail(0.0, 1.4, 0), &still);
    let coarse = size_tail(0.0, 2.1, 10 * room::STEP);
    let heard = std::panic::catch_unwind(|| check_no_slap(&coarse, &still));
    assert!(heard.is_err(), "50 ms steps pass the slap check");
}

#[test]
fn level_plan_holds_for_room() {
    for loops in [0.0, 1.0] {
        let mut p = params(1.0);
        (p.size, p.diffuse, p.shape) = (0.0, 1.0, loops);
        check_loop_level_plan::<Room>(p, 0.03, -40.0);
    }
}

#[test]
fn room_knobs_ease() {
    let p = params(1.0);
    let (rv, pc) = (fresh(&p), RefCell::new(p));
    let ids = [1, 2, 3, 7, 8, 9, 10, 11, 12].map(ParamId);
    check_knobs_ease(&mut bus(&rv, &pc), &ids, &mut |id, v| {
        pc.borrow_mut().write(id, v)
    });
}

#[test]
fn room_noise_and_loudness() {
    let (p, q) = (
        params(0.5),
        ReverbParams {
            mix: 0.5,
            ..ReverbParams::default()
        },
    );
    let (rv, pc) = (fresh(&p), RefCell::new(p));
    let (qv, qc) = (fresh(&q), RefCell::new(q));
    check_sustained_loudness(&mut bus(&rv, &pc), &mut bus(&qv, &qc));
    // The storage noise floor: GRAIN's is meant, and bounded by its own
    // tests.
    let quiet = |p: &ReverbParams| {
        let rv = fresh(p);
        rv.borrow_mut().room_mut().expect("ROOM").grain_off();
        rv
    };
    let (rv, pc) = (quiet(&p), RefCell::new(p));
    let (qv, qc) = (fresh(&q), RefCell::new(q));
    check_noise_floor(&mut bus(&rv, &pc), &mut bus(&qv, &qc), 4.0);
    let mut dense = p;
    dense.diffuse = 1.0;
    let (rv, pc) = (quiet(&dense), RefCell::new(dense));
    let (qv, qc) = (fresh(&q), RefCell::new(q));
    check_noise_floor(&mut bus(&rv, &pc), &mut bus(&qv, &qc), 6.0);
}

/// The return reaches exact zero within 1.5 × its longest RT60, from a
/// noise burst and from a held 1 kHz tone at SIZE 0 (where a ±1 LSB
/// cycle once rang on at 1080 Hz).
#[test]
fn room_falls_silent() {
    for (smear, size, noise) in [(0.0, 0.5, true), (1.0, 0.5, true), (0.0, 0.0, false)] {
        let mut p = params(1.0);
        (p.time, p.smear, p.size) = (1.0, smear, size);
        let seconds = 0.5 + 1.5 * knobs_120(&p).rt60_s + 1.0;
        let (l, r) = if noise {
            noise_burst(&p, seconds)
        } else {
            let (rv, pc) = (fresh(&p), RefCell::new(p));
            let sine = tone(1_000.0, 0.25);
            run(
                &mut bus(&rv, &pc),
                &mut |i| if i < SR as usize / 2 { sine(i) } else { 0.0 },
                seconds,
            )
        };
        let last = 50 * MS;
        assert!(
            l[l.len() - last..]
                .iter()
                .chain(&r[r.len() - last..])
                .all(|&s| s == 0.0),
            "SMEAR {smear} SIZE {size}: still ringing"
        );
    }
}
