// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// One block: Part 1 a FRONT sine at 100 Hz, Part 2 a MID pad at 110 Hz,
/// each with `side` beside its bus.
fn sided(st: &mut SmartState, start: usize, side: Option<&dyn Fn(usize) -> f32>) -> Sides {
    let mut buses: Buses = [[0.0; BLOCK_SIZE]; MAX_PARTS];
    let mut sides: Sides = [None; MAX_PARTS];
    for p in 0..2 {
        let g = sine(100.0 + 10.0 * p as f32, 0.3);
        buses[p] = core::array::from_fn(|i| g(start + i));
        sides[p] = side.map(|f| core::array::from_fn(|i| f(start + i)));
    }
    let mut written = [false; MAX_PARTS];
    (written[0], written[1]) = (true, true);
    run(
        st,
        SmartBlock {
            buses: &mut buses,
            sides: &mut sides,
            written: &written,
            roles: &roles(&[0], &[]),
            kinds: &[PartKind::Tonal; MAX_PARTS],
            wash: Role::Back,
            smart: on(64),
            sample_rate: FS,
        },
    );
    sides
}

#[test]
fn a_side_takes_only_the_bands_that_cut_and_a_listened_part_s_none() {
    let mut st = PartEqs::REST.smart;
    let low = sine(105.0, 0.1);
    let mut last = [None; MAX_PARTS];
    for k in 0..seconds(4.0) {
        last = sided(&mut st, k * BLOCK_SIZE, Some(&low));
        // The FRONT Part is only listened to: its side is never written
        // and its side filters hold nothing.
        let front: [f32; BLOCK_SIZE] = core::array::from_fn(|i| low(k * BLOCK_SIZE + i));
        assert_eq!(last[0].unwrap().map(f32::to_bits), front.map(f32::to_bits));
        assert!(st.side_rests(BASS));
    }
    // The pad's LOW cuts: its side's 105 Hz is cut with it.
    assert!(st.cut(PAD, Band::Low).get() > 2.0);
    assert!(!st.side_rests(PAD));
    let start = (seconds(4.0) - 1) * BLOCK_SIZE;
    let dry: [f32; BLOCK_SIZE] = core::array::from_fn(|i| low(start + i));
    let (wet, dry) = (rms(&last[1].unwrap()), rms(&dry));
    assert!(
        wet < 0.85 * dry,
        "the side's low cut with the bus: {wet} of {dry}"
    );
    // No pad panned (no side this block): its filters rest.
    for k in seconds(4.0)..seconds(4.0) + 4 {
        sided(&mut st, k * BLOCK_SIZE, None);
    }
    assert!(st.side_rests(PAD));
}

#[test]
fn a_part_hears_the_same_listened_to_or_cut() {
    // The pad cut by a FRONT bass heard decimated (the bass is only
    // listened to), against the same bass heard at the full rate (cut
    // itself, by a kit above it it never hears): the pad's cut agrees.
    let gens = clash();
    let mut thin = PartEqs::REST.smart;
    for k in 0..seconds(4.0) {
        block(&mut thin, k * BLOCK_SIZE, &gens, &roles(&[0], &[]), on(64));
    }
    // HIGH's level through half the rate: a 6.4 kHz tone on a FRONT Part
    // cuts a MID Part's HIGH as a FRONT 100 Hz tone cuts its LOW.
    let hi: [Gen; MAX_PARTS] = core::array::from_fn(|p| -> Gen {
        let (a, b) = (sine(6_400.0, 0.3), sine(6_000.0, 0.2));
        match p {
            0 => Box::new(move |n| Some(a(n))),
            1 => Box::new(move |n| Some(b(n))),
            _ => Box::new(|_| None),
        }
    });
    let mut high = PartEqs::REST.smart;
    for k in 0..seconds(4.0) {
        block(&mut high, k * BLOCK_SIZE, &hi, &roles(&[0], &[]), on(64));
    }
    let (lo, hi) = (
        thin.cut(PAD, Band::Low).get(),
        high.cut(PAD, Band::High).get(),
    );
    // LOW's reach is the mud's (full to 12 dB under), HIGH's the clear
    // bands' (3.5 dB under: 4 dB × 8.5 / 12).
    assert!(lo > 3.9, "{lo}");
    assert!((hi - 4.0 * 8.5 / 12.0).abs() < 0.35, "{hi}");
}
