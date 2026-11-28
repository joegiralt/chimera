// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn wrap_q_wraps_both_ways() {
    let w = 10u64 << 32;
    assert_eq!(wrap_q(3 << 32, w), 3 << 32);
    assert_eq!(wrap_q(-(3 << 32), w), 7 << 32);
    assert_eq!(wrap_q(13 << 32, w), 3 << 32);
    assert_eq!(wrap_q(43 << 32, w), 3 << 32);
    assert_eq!(wrap_q(-(43 << 32), w), 7 << 32);
}

/// The engine's fixed-point lock agrees with `lock`.
#[test]
fn lock_at_is_lock() {
    let mut s = Stretch::IDLE;
    let p = 109.3f32;
    (s.period, s.pf, s.inv_p) = (Pos::from_f32(p).0, p, 1.0 / p);
    let k = Block {
        ws: 0,
        hi: 100_000,
        wq: 100_000 << 32,
        tiny: false,
        span: 0,
        lift_k: 1.0,
        locked: true,
        hold: 0.0,
        half: 240,
        inv_half: 1.0 / 240.0,
        off: 0,
        tstep: 0,
        rev: false,
    };
    for (h, t) in [
        (50_000.25, 1_234.5),
        (1_000.0, 90_000.75),
        (777.7, 777.0),
        (1_000.0, 940.0),
        (940.0, 1_000.0),
    ] {
        let got = s.lock_at(Pos::from_f32(h), Pos::from_f32(t), k);
        let want = lock(h, t, p);
        let got = got.whole() as f32 + got.frac();
        assert!((got - want).abs() < 0.02, "{h}, {t}: {got} against {want}");
    }
}

/// `held` of `frames` (≤ 224) frames, sample `i` at `i · 16` (12 bits)
/// after a `Plain` descriptor at 48 kHz, and its length.
fn ramp(frames: usize) -> ([u8; 16 + 336], usize) {
    ramp_of(frames, 0, 16)
}

/// `ramp`, sample `i` at `base + i · step`.
fn ramp_of(frames: usize, base: usize, step: usize) -> ([u8; 16 + 336], usize) {
    use super::super::super::read::{DESC_LEN, Descriptor, Shape};
    let d = Descriptor::whole(Shape::Plain, 1, 48_000).unwrap();
    let mut x = [0i16; 224];
    for (i, y) in x.iter_mut().enumerate() {
        *y = ((base + i * step) % 2_048) as i16;
    }
    let mut held = [0u8; 16 + 336];
    held[..DESC_LEN].copy_from_slice(&d.to_bytes());
    crate::storage::twelve::pack12(&x[..frames], &mut held[DESC_LEN..]);
    (held, DESC_LEN + 3 * frames / 2)
}

/// A wrap carries the grain's value at the share it plays next: the
/// new grain's `g + dg`, not the last sample's `g`. In the loop, what
/// it read the sample before against the same place wrapped; before a
/// block (the run-up), what it reads against where it lands. A waveform
/// loop's grain wraps bare. A slow ramp, so the jump is one whole
/// periods could leave (within an eighth of the level): it lifts.
#[test]
fn wrap_carries_the_next_share() {
    let (held, n) = ramp_of(128, 1_024, 1);
    let v = SourceView::new(&held[..n]).unwrap();
    let mut s = Stretch::IDLE;
    (s.heads, s.hi, s.span) = ([at(1), at(40)], [40; 2], [32 << 32; 2]);
    (s.g, s.dg, s.peak) = (0.25, 0.25, 0.5);
    s.wrap(&v, 0.0);
    assert_eq!(s.hold, 0.0, "lifts");
    assert_eq!(s.heads[1], at(8));
    let want = smooth(0.5) * (v.read(at(40)) - v.read(at(8)));
    assert!((s.carry - want).abs() < 1e-6, "{} against {want}", s.carry);

    let k = Block {
        ws: 1,
        hi: 100,
        wq: 99 << 32,
        span: 30 << 32,
        tiny: false,
        lift_k: 1.0,
        locked: false,
        hold: 0.0,
        half: 1_000,
        inv_half: 0.001,
        off: 0,
        tstep: 0,
        rev: false,
    };
    let mut out = [0.0; BLOCK_SIZE];
    for tiny in [false, true] {
        let mut s = Stretch::IDLE;
        let h1 = Pos::from_f32(39.9);
        (s.heads, s.hi, s.span) = ([at(1), h1], [1_000, 40], [30 << 32; 2]);
        (s.g, s.dg, s.tiny) = (0.25, 0.25, [tiny; 2]);
        s.clock = GrainClock {
            t: at(1),
            len: 1_000,
            pos: 0,
        };
        // A quarter frame a sample: one wrap, at the first sample.
        s.play(&mut out, &v, &k, (1 << 30, 0), 0);
        let want = if tiny {
            0.0
        } else {
            smooth(0.75) * (v.read(h1) - v.read(Pos::from_f32(9.9)))
        };
        let got = s.carry * s.carry_w;
        assert!((got - want).abs() < 1e-5, "{got} against {want}");
    }
}

/// A locked wrap whose jump whole periods can't leave (a steep ramp: a
/// quarter of full scale against a level of a half), or one with a hold
/// still in play, holds the output rather than lifting the jump.
#[test]
fn a_jump_periods_cant_explain_holds() {
    let (held, n) = ramp(128);
    let v = SourceView::new(&held[..n]).unwrap();
    let mut s = Stretch::IDLE;
    (s.heads, s.hi, s.span) = ([at(1), at(40)], [40; 2], [32 << 32; 2]);
    (s.g, s.dg, s.peak, s.prev) = (0.25, 0.25, 0.5, 0.3);
    s.wrap(&v, 0.0);
    assert_eq!((s.hold, s.carry), (1.0, 0.3));

    let (held, n) = ramp_of(128, 1_024, 1);
    let v = SourceView::new(&held[..n]).unwrap();
    let mut s = Stretch::IDLE;
    (s.heads, s.hi, s.span) = ([at(1), at(40)], [40; 2], [32 << 32; 2]);
    (s.g, s.dg, s.peak, s.prev) = (0.25, 0.25, 0.5, 0.3);
    (s.hold, s.carry, s.carry_w) = (1.0, 0.6, 0.5);
    s.wrap(&v, 0.0);
    assert_eq!((s.hold, s.carry), (1.0, 0.3), "a hold in play");
}

/// A hold leaves at the output's slope and comes to rest where its
/// moves add up to, within an eighth past the level; with no room for a
/// move it steps to rest at once.
#[test]
fn hold_leaves_at_the_slope_and_rests_in_bounds() {
    for (o, prev, x) in [
        (0.1f32, 0.09f32, 0.2f32),
        (-0.3, -0.28, 0.1),
        (0.5, 0.4, 0.0),
    ] {
        let (mut c, mut vel, k) = hold_from(o, prev, x.abs());
        let level = o.abs().max(x.abs());
        if k > 0.0 {
            assert!((c - (2.0 * o - prev)).abs() < 1e-6, "{o}: leaves at {c}");
        }
        for _ in 0..1_000 {
            assert!(c.abs() <= 1.125 * level + 1e-6, "{o}: {c} past {level}");
            c += vel;
            vel *= k;
        }
        let want = clampf(o + 12.0 * (o - prev), -1.125 * level, 1.125 * level);
        assert!(
            (c - want).abs() < 2e-3 || k == 0.0,
            "{o}: rests at {c}, want {want}"
        );
    }
}
/// A loud wave crossing 0 at a wrap (`|o|` small, the grains' block at
/// 0.8) moves on at its slope: with `|o|` alone for its level the hold
/// rested at once, a stall the QA flagged at 8.4× on TX BASS.
#[test]
fn a_loud_wave_crossing_0_moves_on() {
    let (c, vel, k) = hold_from(-0.099, -0.085, 0.8);
    assert!(k > 0.5 && vel < 0.0, "rests at once: {c}, {vel}, {k}");
    assert!((c - (-0.113)).abs() < 1e-6, "{c}");
}

/// MONO's wrap is whole periods inside the window, even where the
/// window is a whole number of them and `w / P` rounds up in `f32`
/// (P = 2.13, w = 213: a source of 216 frames at `inc` 16).
#[test]
fn mono_span_fits_the_window() {
    let (held, n) = ramp(216);
    let v = SourceView::new(&held[..n]).unwrap();
    let p = 2.13f32;
    let mut s = Stretch::IDLE;
    (s.period, s.pf, s.inv_p) = (Pos::from_f32(p).0, p, 1.0 / p);
    let k = s.block(&v, (16.0, 16.0), (0.0, 0.0, 0.0), 1.0, 48_000);
    assert_eq!(k.hi - k.ws, 213);
    assert!(k.locked);
    assert!(k.span <= k.wq, "{} > {}", k.span, k.wq);
    assert!(k.span + s.period > k.wq);
}
