// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::part_eq::smart::{Amount, Caps, CutDb, SmartEq};

/// AMOUNT's curve (by ear, 2026-11-19: "Deep is like 75 % of the slider",
/// and the top keeps going past good, so there is always more to reach
/// for): how deep BACK yields under FRONT at four AMOUNTs, one rank apart
/// 2/3 of each. 64 is polite (4 dB one rank, 6 two, everywhere); 95 is
/// DEEP (LOW and LOW MID 8 and 12 dB, the kick's dip 10 and 15); 127 is
/// OVER, provisional until judged by ear (14 and 21 dB, the kick 18
/// and 27, HIGH MID and HIGH 6 and 9). Re-tune here: `CAPS` follows.
pub const KNOTS: [(Amount, Caps); 4] = [
    (amount(0), caps(0.0, 0.0, 0.0)),
    (amount(64), caps(6.0, 6.0, 6.0)),
    (amount(95), caps(12.0, 6.0, 15.0)),
    (amount(127), caps(21.0, 9.0, 27.0)),
];

const fn amount(code: u8) -> Amount {
    match Amount::from_code(code) {
        Some(a) => a,
        None => panic!("an AMOUNT is 0..=127"),
    }
}

const fn caps(mud: f32, clear: f32, kick: f32) -> Caps {
    assert!(mud <= CutDb::MAX.get() && clear <= CutDb::MAX.get() && kick <= CutDb::MAX.get());
    Caps {
        mud: CutDb::new(mud),
        clear: CutDb::new(clear),
        kick: CutDb::new(kick),
    }
}

/// A monotone cubic through `KNOTS` (Fritsch and Carlson's: each knot's
/// slope the harmonic mean of its two chords', 0 where they differ in
/// sign or one is flat), at AMOUNT `x`: smooth, and never past a knot's
/// value between knots, so more AMOUNT is never a shallower cut.
const fn curve(ys: [f32; 4], x: f32) -> f32 {
    let xs = [
        KNOTS[0].0.code() as f32,
        KNOTS[1].0.code() as f32,
        KNOTS[2].0.code() as f32,
        KNOTS[3].0.code() as f32,
    ];
    let mut chord = [0.0f32; 3];
    let mut i = 0;
    while i < 3 {
        chord[i] = (ys[i + 1] - ys[i]) / (xs[i + 1] - xs[i]);
        i += 1;
    }
    // The ends take their one chord's slope.
    let mut slope = [chord[0], 0.0, 0.0, chord[2]];
    i = 1;
    while i < 3 {
        if chord[i - 1] * chord[i] > 0.0 {
            slope[i] = 2.0 * chord[i - 1] * chord[i] / (chord[i - 1] + chord[i]);
        }
        i += 1;
    }
    i = 0;
    while i < 2 && x > xs[i + 1] {
        i += 1;
    }
    let h = xs[i + 1] - xs[i];
    let t = (x - xs[i]) / h;
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * ys[i]
        + (t3 - 2.0 * t2 + t) * h * slope[i]
        + (-2.0 * t3 + 3.0 * t2) * ys[i + 1]
        + (t3 - t2) * h * slope[i + 1]
}

/// How deep SMART EQ may cut at each AMOUNT: `KNOTS`' curve, by code.
static CAPS: [Caps; Amount::MAX as usize + 1] = {
    let mut t = [Caps::NONE; Amount::MAX as usize + 1];
    let (k0, k1, k2, k3) = (KNOTS[0].1, KNOTS[1].1, KNOTS[2].1, KNOTS[3].1);
    let mut a = 0;
    while a < t.len() {
        let x = a as f32;
        t[a] = Caps {
            mud: CutDb::new(curve(
                [k0.mud.get(), k1.mud.get(), k2.mud.get(), k3.mud.get()],
                x,
            )),
            clear: CutDb::new(curve(
                [
                    k0.clear.get(),
                    k1.clear.get(),
                    k2.clear.get(),
                    k3.clear.get(),
                ],
                x,
            )),
            kick: CutDb::new(curve(
                [k0.kick.get(), k1.kick.get(), k2.kick.get(), k3.kick.get()],
                x,
            )),
        };
        a += 1;
    }
    t
};

/// How deep `smart` may cut: its AMOUNT's on the curve, nothing off.
#[inline(always)]
pub fn caps_at(smart: SmartEq) -> Caps {
    if smart.listens() {
        CAPS[usize::from(smart.amount().code())]
    } else {
        Caps::NONE
    }
}
