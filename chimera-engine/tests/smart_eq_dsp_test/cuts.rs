// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn a_front_bass_cuts_a_mid_pads_low_band_and_is_never_touched() {
    let mut st = PartEqs::REST.smart;
    let (gens, r) = (clash(), roles(&[0], &[]));
    for k in 0..seconds(4.0) {
        let (input, out) = block(&mut st, k * BLOCK_SIZE, &gens, &r, on(64));
        assert_eq!(
            input[BASS.index()].map(f32::to_bits),
            out[BASS.index()].map(f32::to_bits),
            "the FRONT bass is never written"
        );
    }
    let low = st.cut(PAD, Band::Low).get();
    // The pad sits ~3.5 dB under the bass there: 4 dB × (12 − 3.5) / 12.
    assert!(
        low > 2.0 && low <= 4.0 + 1e-3,
        "pad LOW cut {low} dB, one rank: up to 4 dB"
    );
    for b in [Band::HighMid, Band::High] {
        assert_eq!(st.cut(PAD, b), CutDb::ZERO, "nothing above plays in {b:?}");
    }
    for b in Band::ALL {
        assert_eq!(st.cut(BASS, b), CutDb::ZERO);
    }
    // Two ranks (BACK under FRONT) go deeper; AMOUNT's curve goes on past
    // polite: DEEP (95) twice as deep in LOW, OVER (127) three and a half
    // times.
    let cut_at = |amount: u8, r: &[Role; MAX_PARTS]| {
        let mut st = PartEqs::REST.smart;
        for k in 0..seconds(8.0) {
            block(&mut st, k * BLOCK_SIZE, &gens, r, on(amount));
        }
        st.cut(PAD, Band::Low).get()
    };
    let polite = cut_at(64, &r);
    let b = cut_at(64, &roles(&[0], &[1]));
    assert!(
        b > polite && b <= 6.0 + 1e-3,
        "BACK {b} dB, MID {polite} dB"
    );
    let (deep, over) = (cut_at(95, &r), cut_at(127, &r));
    assert!((deep / polite - 2.0).abs() < 0.1, "DEEP {deep} of {polite}");
    assert!(
        (over / polite - 3.5).abs() < 0.15,
        "OVER {over} of {polite}"
    );
}

#[test]
fn the_pads_low_band_dips_its_110_hz_and_leaves_its_highs() {
    let mut st = PartEqs::REST.smart;
    let (gens, r) = (clash(), roles(&[0], &[]));
    let n = seconds(5.0);
    let (mut xi, mut xo) = (Vec::new(), Vec::new());
    for k in 0..n {
        let (i, o) = block(&mut st, k * BLOCK_SIZE, &gens, &r, on(64));
        if k >= n - seconds(1.0) {
            xi.extend_from_slice(&i[PAD.index()]);
            xo.extend_from_slice(&o[PAD.index()]);
        }
    }
    let start = (n - seconds(1.0)) * BLOCK_SIZE;
    let cut = st.cut(PAD, Band::Low).get() as f64;
    let db = |hz| 20.0 * (tone(&xo, start, hz) / tone(&xi, start, hz)).log10();
    let (lo, hi) = (db(110.0), db(7_000.0));
    assert!(
        lo < -0.7 * cut,
        "110 Hz down {lo:.2} dB for a {cut:.2} dB cut"
    );
    assert!(hi.abs() < 0.3, "7 kHz moved {hi:.2} dB");
}

#[test]
fn no_gain_moves_more_than_a_thousandth_of_a_db_a_sample() {
    const STEP_DB: f32 = 0.001;
    let mut st = PartEqs::REST.smart;
    let gens = clash();
    let r = roles(&[0], &[1]);
    let mut last = [[0.0f32; 4]; MAX_PARTS];
    let mut worst = 0.0f32;
    for k in 0..seconds(30.0) {
        // On full, off, on, AMOUNT jumping 127 ↔ 0: every jump a target's.
        let smart = match k / seconds(3.0) % 4 {
            0 => on(64),
            1 => SmartEq::OFF,
            2 => on(0),
            _ => on(64),
        };
        block(&mut st, k * BLOCK_SIZE, &gens, &r, smart);
        for p in PartId::ALL {
            for b in Band::ALL {
                let db = 20.0 * (1.0 + st.dip(p, b)).log10();
                let step = (db - last[p.index()][b.index()]).abs() / BLOCK_SIZE as f32;
                worst = worst.max(step);
                last[p.index()][b.index()] = db;
            }
        }
    }
    assert!(worst > 0.0 && worst <= STEP_DB, "{worst} dB a sample");
}

#[test]
fn off_or_amount_zero_never_touches_a_bus_and_rests() {
    for smart in [
        SmartEq::OFF,
        on(0),
        SmartEq::new(Switch::Off, Amount::from_code(127).unwrap()),
    ] {
        let mut st = PartEqs::REST.smart;
        let (gens, r) = (clash(), roles(&[0], &[]));
        for k in 0..seconds(1.0) {
            let (i, o) = block(&mut st, k * BLOCK_SIZE, &gens, &r, smart);
            assert_eq!(
                i.map(|b| b.map(f32::to_bits)),
                o.map(|b| b.map(f32::to_bits))
            );
        }
        assert_eq!(st, SmartState::REST);
        assert!(!st.live());
    }
}

#[test]
fn switched_off_it_lets_go_slowly_then_rests() {
    let mut st = PartEqs::REST.smart;
    let (gens, r) = (clash(), roles(&[0], &[]));
    let mut k = 0;
    while k < seconds(4.0) {
        block(&mut st, k * BLOCK_SIZE, &gens, &r, on(64));
        k += 1;
    }
    let was = st.cut(PAD, Band::Low).get();
    block(&mut st, k * BLOCK_SIZE, &gens, &r, SmartEq::OFF);
    assert!(st.cut(PAD, Band::Low).get() > 0.99 * was, "no snap");
    let mut t = 0;
    while st.live() {
        k += 1;
        t += 1;
        block(&mut st, k * BLOCK_SIZE, &gens, &r, SmartEq::OFF);
        assert!(t < seconds(20.0), "rests within 20 s");
    }
    assert!(
        t > seconds(5.0),
        "released over {} s",
        t as f32 * BLOCK_SIZE as f32 / FS as f32
    );
    assert_eq!(st, SmartState::REST);
    let (i, o) = block(&mut st, k * BLOCK_SIZE, &gens, &r, SmartEq::OFF);
    assert_eq!(
        i.map(|b| b.map(f32::to_bits)),
        o.map(|b| b.map(f32::to_bits))
    );
}

#[test]
fn silence_after_sound_leaves_no_subnormals() {
    let mut st = PartEqs::REST.smart;
    let r = roles(&[0], &[]);
    let loud = clash();
    // Sound, then the buses still written but decaying to nothing.
    let fading: [Gen; MAX_PARTS] = core::array::from_fn(|p| -> Gen {
        let g = sine(110.0 * (p + 1) as f32, 0.3);
        let start = seconds(3.0) * BLOCK_SIZE;
        Box::new(move |n| Some(g(n) * (-((n.saturating_sub(start)) as f32) / 2_000.0).exp()))
    });
    for k in 0..seconds(3.0) {
        block(&mut st, k * BLOCK_SIZE, &loud, &r, on(64));
    }
    for k in seconds(3.0)..seconds(25.0) {
        block(&mut st, k * BLOCK_SIZE, &fading, &r, on(64));
        for v in st.memory() {
            assert!(
                v == 0.0 || v.abs() >= f32::MIN_POSITIVE,
                "subnormal {v:e} at block {k}"
            );
        }
    }
}

#[test]
fn a_nan_on_a_bus_rests_only_that_parts_filters() {
    let mut st = PartEqs::REST.smart;
    let r = roles(&[0], &[]);
    let gens = clash();
    for k in 0..seconds(2.0) {
        block(&mut st, k * BLOCK_SIZE, &gens, &r, on(64));
    }
    let bad: [Gen; MAX_PARTS] = core::array::from_fn(|p| -> Gen {
        let g = sine(110.0, 0.2);
        if p == 1 {
            Box::new(|_| Some(f32::NAN))
        } else {
            Box::new(move |n| Some(g(n)))
        }
    });
    block(&mut st, seconds(2.0) * BLOCK_SIZE, &bad, &r, on(64));
    for v in st.memory() {
        assert!(v.is_finite());
    }
    for b in Band::ALL {
        assert!(st.cut(PAD, b).get().is_finite());
    }
}

#[test]
fn a_ringing_tail_keeps_its_mud_cut_and_lets_go_smoothly() {
    // A MID chord struck every 4 s and left to ring (τ 1.5 s, as MODAL's
    // long tails) under a steady FRONT bass: while it rings within 12 dB
    // of the bass it keeps its LOW cut whole (by ear, 2026-11-19: tails
    // muddy the mix); it lets go only as the ring falls far under.
    let bass = sine(100.0, 0.3);
    let ring = sine(110.0, 0.25);
    let strike = 4.0 * FS as f32;
    let gens: [Gen; MAX_PARTS] = core::array::from_fn(|p| -> Gen {
        match p {
            0 => Box::new(move |n| Some(bass(n))),
            1 => Box::new(move |n| {
                let t = (n as f32 % strike) / FS as f32;
                Some(ring(n) * (-t / 1.5).exp())
            }),
            _ => Box::new(|_| None),
        }
    });
    let r = roles(&[0], &[]);
    let mut st = PartEqs::REST.smart;
    let mut low = Vec::new();
    for k in 0..seconds(12.0) {
        block(&mut st, k * BLOCK_SIZE, &gens, &r, on(64));
        low.push(st.cut(PAD, Band::Low).get());
    }
    let at = |s: f32| low[seconds(s)];
    // The third strike (8 s): its cut built, then its ring 3 s later
    // (−17 dB from the strike, ~13 dB under the bass) still holds most.
    assert!(at(9.0) > 3.5, "{} dB a second into the ring", at(9.0));
    assert!(
        at(11.0) > 0.75 * at(9.0),
        "{} dB 3 s into the ring",
        at(11.0)
    );
}
