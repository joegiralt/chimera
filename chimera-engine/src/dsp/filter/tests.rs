// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::hw::{BLOCK_SIZE, SAMPLE_RATE};

/// The type a fade leaves is zeroed when it ends, its states and ramps,
/// so it is clean the next time it is entered (spec § 1).
#[test]
fn a_type_left_is_zeroed_when_its_fade_ends() {
    let mut p = FilterParams::default();
    (p.cutoff, p.resonance) = (800.0, 0.9);
    let mut f = Filter::new();
    let block = |f: &mut Filter, p: &FilterParams, b: usize| {
        let mut buf: [f32; BLOCK_SIZE] =
            core::array::from_fn(|i| 0.5 * (((b * BLOCK_SIZE + i) % 300) as f32 / 150.0 - 1.0));
        f.process(&mut buf, p, SAMPLE_RATE, &FilterMods::NONE);
    };
    for (from, to) in [
        (FilterKind::K2040, FilterKind::Svf),
        (FilterKind::Svf, FilterKind::Dirty),
        (FilterKind::Dirty, FilterKind::K2040),
        (FilterKind::K2040, FilterKind::Ladder),
        (FilterKind::Ladder, FilterKind::Svf),
        (FilterKind::Svf, FilterKind::Sem),
        (FilterKind::Sem, FilterKind::Ladder),
    ] {
        p.set_kind(from);
        for b in 0..8 {
            block(&mut f, &p, b);
        }
        p.set_kind(to);
        for b in 0..2 {
            block(&mut f, &p, b);
            // Mid-fade, the old type still runs.
            if b == 0 {
                assert!(match from {
                    FilterKind::Svf => f.clean.rings(),
                    // The slot is LADDER's now; the 2040 rings in the carry.
                    FilterKind::K2040 if to == FilterKind::Ladder => {
                        f.fade
                            .is_some_and(|d| d.carry.iter().any(|s| s.abs() > 1e-5))
                    }
                    FilterKind::K2040 | FilterKind::Ladder => f.poles.rings(p.voice),
                    FilterKind::Dirty => f.dirty.rings(),
                    FilterKind::Sem => f.sem.rings(),
                });
            }
        }
        let (rings, ramped) = match from {
            FilterKind::Svf => (f.clean.rings(), f.clean.last_g().is_some()),
            // The slot passed to LADDER, which holds it and rings; the
            // 2040's carry is gone with the fade.
            FilterKind::K2040 if to == FilterKind::Ladder => {
                let held = matches!(f.poles, Poles::Ladder(_)) && f.poles.rings(p.voice);
                (f.fade.is_some() || !held, false)
            }
            FilterKind::K2040 | FilterKind::Ladder => {
                (f.poles.rings(p.voice), f.poles.parts().1.is_some())
            }
            FilterKind::Dirty => (f.dirty.rings(), f.dirty.last_f().is_some()),
            FilterKind::Sem => (f.sem.rings(), f.sem.last_g().is_some()),
        };
        assert!(!rings && !ramped, "{from:?} → {to:?}");
        assert!(f.rings(), "{to:?} runs");
    }
}
