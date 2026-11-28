// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::parts::prime_ms;
use super::layout::{Layout, Lens};
use super::{DIFF, DIFFUSER_MS, Frac, LoopEngine, PER_MS, Sign, Spread, TAPS, Tap};

const fn tap(stage: usize, at: f32) -> Tap {
    // A line after an odd number of stage allpasses carries their sign:
    // flipping it keeps every tap in phase with the model the fits ran on.
    Tap {
        lp: 0,
        stage,
        at: Frac::new(at),
        sign: if stage.is_multiple_of(2) {
            Sign::Plus
        } else {
            Sign::Minus
        },
    }
}

/// HALL: one loop, four stages (§ LOOP engine's table), SIZE's k from
/// 0.111 to 1 (the round trip 120 → 600 ms); its plate zone is in the
/// knobs (`reverb::plate_pull`).
pub type Hall = LoopEngine<1, 4>;

const HALL_LENS: Lens<1, 4> = Lens {
    pre: (125.0 * PER_MS) as usize,
    diffuser: {
        let mut d = [0; DIFF];
        let mut j = 0;
        while j < DIFF {
            d[j] = (DIFFUSER_MS[j] * PER_MS * Spread::HI + 0.5) as usize;
            j += 1;
        }
        d
    },
    delay: [[
        prime_ms(113.0),
        prime_ms(157.0),
        prime_ms(124.0),
        prime_ms(146.0),
    ]],
    ap: [[
        prime_ms(11.0),
        prime_ms(17.0),
        prime_ms(13.0),
        prime_ms(19.0),
    ]],
};

impl Layout<1, 4> for Hall {
    const LENS: Lens<1, 4> = HALL_LENS;
    /// Our own places (ADR 0095 § HALL, as built), searched with the
    /// presets' knobs held: L on S1, S2, S3, S1, S2, S3, S4, S4; R on S2,
    /// S3, S4, S2, S3, S4, S1, S1.
    const TAPS: [[Tap; TAPS]; 2] = [
        [
            tap(0, 0.62),
            tap(1, 0.55),
            tap(2, 0.30),
            tap(0, 0.17),
            tap(1, 0.24),
            tap(2, 0.48),
            tap(3, 0.06),
            tap(3, 0.82),
        ],
        [
            tap(1, 0.02),
            tap(2, 0.90),
            tap(3, 0.93),
            tap(1, 0.48),
            tap(2, 0.57),
            tap(3, 0.26),
            tap(0, 0.43),
            tap(0, 0.60),
        ],
    ];
    /// Stages 1's and 3's.
    const SMEARED: [(usize, usize); 2] = [(0, 0), (0, 2)];
    const INJECT: [f32; 1] = [0.5];
    const SMEAR_CAP: f32 = crate::dsp::reverb::HALL.smear_cap;
}
