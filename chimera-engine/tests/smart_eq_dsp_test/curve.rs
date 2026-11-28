// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn amount_s_curve_passes_its_knots_and_only_ever_deepens() {
    use chimera_engine::part_eq::dsp::smart::{KNOTS, caps_at};
    use chimera_engine::part_eq::smart::Caps;
    let at = |a: u8| caps_at(on(a));
    for (amount, caps) in KNOTS {
        let got = if amount.code() == 0 {
            Caps::NONE
        } else {
            at(amount.code())
        };
        for (g, w) in [
            (got.mud, caps.mud),
            (got.clear, caps.clear),
            (got.kick, caps.kick),
        ] {
            assert!(
                (g.get() - w.get()).abs() < 1e-4,
                "AMOUNT {}: {g:?} for {w:?}",
                amount.code()
            );
        }
    }
    // Polite at 64, DEEP at 95 (75 % of the slider), OVER at 127: BACK
    // under FRONT; one rank is 2/3.
    assert_eq!(at(64).mud, CutDb::new(6.0));
    assert_eq!(
        (at(95).mud, at(95).clear, at(95).kick),
        (CutDb::new(12.0), CutDb::new(6.0), CutDb::new(15.0))
    );
    assert_eq!((at(127).mud, at(127).kick), (CutDb::new(21.0), CutDb::MAX));
    // More AMOUNT is never a shallower cut, and never a jump.
    for a in 1..=127u8 {
        let (lo, hi) = (at(a - 1), at(a));
        let lo = if a == 1 { Caps::NONE } else { lo };
        for (l, h) in [(lo.mud, hi.mud), (lo.clear, hi.clear), (lo.kick, hi.kick)] {
            assert!(h.get() >= l.get() - 1e-5, "AMOUNT {a}");
            assert!(
                h.get() - l.get() < 0.5,
                "AMOUNT {a} jumps {} dB",
                h.get() - l.get()
            );
        }
    }
    assert_eq!(caps_at(SmartEq::OFF), Caps::NONE);
}
