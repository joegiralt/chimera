// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// 8 mapped knobs swept 0→127 over 2 s, FLT's `hands` each turned every
/// pass: no publish overflows, the budget is full, every knob glides and
/// arrives.
fn sweep(hands: &[EncoderId]) {
    let mut b = Bench::algo();
    let knobs = eight_knobs();
    for (i, k) in knobs.iter().enumerate() {
        b.map(P1, 20 + i as u8, k.addr);
        // From the bottom, so the first CC is no jump.
        let s = b.ui.project_mut().edit_part(P1).sound;
        let mut blk = s.params.block_mut(k.addr.block).unwrap();
        blk.set(k.addr.param, k.spec.denormalize(0.0));
    }
    // The filter mid-range: each hand tick moves its knob.
    let f = &mut b.ui.project_mut().edit_part(P1).sound.params.filter;
    f.cutoff = spec(CUTOFF).denormalize(0.5);
    f.resonance = spec(RESO).denormalize(0.5);
    b.publish();
    b.note();
    b.reset_most();
    b.go_to_page(FILTER.id);
    let mut steps = vec![0.0f32; knobs.len()];
    let mut last: Vec<f32> = knobs.iter().map(|k| b.played(k.addr)).collect();
    let (n, mut was) = (500, u8::MAX);
    for t in 0..=n {
        let v = (127 * t / n) as u8;
        let ccs: Vec<_> = if v == was {
            Vec::new()
        } else {
            (0..knobs.len())
                .map(|i| b.ev(P1, 20 + i as u8, v))
                .collect()
        };
        was = v;
        let d = if t % 2 == 0 { 1 } else { -1 };
        let turn = hands
            .iter()
            .fold(Input::default(), |i, &e| i.and_turn(e, d));
        b.pass_with(ccs, Some(turn), PASS_MS, 0);
        for _ in 0..PASS_BLOCKS {
            b.render();
            for (i, k) in knobs.iter().enumerate() {
                let now = b.played(k.addr);
                steps[i] = steps[i].max((now - last[i]).abs());
                last[i] = now;
            }
        }
    }
    // Full, never over: the CC knobs, the hand's, and one kept for a key.
    assert_eq!(b.most as usize, MOVES - 1, "a publish of {} moves", b.most);
    b.passes(200);
    for (i, k) in knobs.iter().enumerate() {
        assert_eq!(b.place(P1, k.addr), 1.0, "{:?} swept to the top", k.addr);
        let bound = 2.0 * (1.0 - coeff(k.tau, SAMPLE_RATE)) * FAST_JUMP;
        assert!(
            steps[i] <= bound,
            "{:?} {}: {} a block, bound {bound}",
            k.addr,
            k.spec.label,
            steps[i]
        );
    }
}

#[test]
fn cc_sweep_never_snaps() {
    sweep(&[EncoderId::F]);
}

/// Two knobs turned each pass: the CCs give up a write for each.
#[test]
fn cc_sweep_under_two_hands_never_overflows() {
    sweep(&[EncoderId::F, EncoderId::C]);
}

#[test]
fn slow_cc74_step_bound() {
    let mut s = Sound::plain_init(EngineType::Va);
    s.params.filter.cutoff = spec(CUTOFF).min;
    s.params.filter.resonance =
        0.8 * spec(ParamAddr::new(BlockRef::Filter, FilterParams::RESONANCE)).max;
    let mut b = Bench::new(s);
    b.map(P1, 74, CUTOFF);
    b.note();
    let mut last = b.inst.played(CUTOFF);
    let mut most = 0.0f32;
    for v in 0..=127u8 {
        for k in 0..20 {
            let ccs = if k == 0 { vec![(74, v)] } else { vec![] };
            b.pass(&ccs);
            let now = b.inst.played(CUTOFF);
            for (a, z) in last.iter().zip(&now) {
                if *a > 0.0 && *z > 0.0 {
                    most = most.max((z / a).log2().abs());
                }
            }
            last = now;
        }
    }
    b.passes(50);
    assert_eq!(b.stored(P1, CUTOFF), spec(CUTOFF).max);
    // Per pass of three blocks: no block of the three moves more.
    assert!(most <= 0.03, "{most} octave in a pass");
}

/// A block each 1 ms pass: the audio takes each publish.
#[test]
fn p_lock_crosses_in_floor() {
    let mut b = Bench::algo();
    b.map(P1, 74, CUTOFF);
    b.pass_with(vec![b.ev(P1, 74, 0)], None, 1, 1);
    for _ in 0..1_000 {
        b.pass_with(vec![], None, 1, 1);
    }
    assert_eq!(b.place(P1, CUTOFF), 0.0);
    b.pass_with(vec![b.ev(P1, 74, 100)], None, 1, 1);
    let to = spec(CUTOFF).denormalize(place_of(100));
    let mut ms = 0;
    while b.stored(P1, CUTOFF) != to {
        b.pass_with(vec![], None, 1, 1);
        ms += 1;
        assert!(ms <= 15, "not there in 15 ms");
    }
    assert!(ms >= 10, "crossed in {ms} ms: a jump, not a ramp");
}

#[test]
fn stepped_cc_hysteresis() {
    let mut b = Bench::algo();
    b.map(P1, 30, TYPE);
    let mut changes = 0;
    let mut was = b.stored(P1, TYPE);
    assert_eq!(was, 0.0);
    // Five TYPEs: the boundary between the third and the fourth is at 76/77.
    for v in [76, 77, 76, 77] {
        b.pass(&[(30, v)]);
        let now = b.stored(P1, TYPE);
        changes += usize::from(now != was);
        was = now;
    }
    assert_eq!(changes, 1, "76/77/76/77 at a boundary moves once");
    assert_eq!(was, 2.0);
    b.pass(&[(30, 79)]);
    assert_eq!(b.stored(P1, TYPE), 3.0, "2 counts past it, it moves");
}
