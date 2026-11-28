// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::drums::{knobs, run_hit, settings};

const ALL: [Id; 5] = [
    Id::VoxKick,
    Id::VoxSnare,
    Id::VoxHat,
    Id::VoxClick,
    Id::VoxRoll,
];

/// Zero crossings a second: where the energy sits, roughly.
fn zcr(x: &[f32]) -> f32 {
    let n = x
        .windows(2)
        .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
        .count();
    n as f32 / (x.len() as f32 / FS)
}

/// The first difference's RMS over the signal's: brightness.
fn bright(x: &[f32]) -> f32 {
    let d: f32 = x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
    (d / x.iter().map(|v| v * v).sum::<f32>()).sqrt()
}

#[test]
fn tract_moves_every_machine() {
    for id in ALL {
        let at = |t: f32| {
            let mut k = knobs(id, settings(id)[0].1);
            // Only TRACT's sources: no pop, boom, hum or flaps.
            match id {
                Id::VoxKick => (k[2], k[3], k[5], k[4]) = (0.0, 0.0, 0.0, 1.0),
                Id::VoxClick => (k[1], k[3]) = (0.0, 1.0),
                _ => {}
            }
            k[tract_knob(id)] = t;
            let x = run_hit(build(id, k, 1.0, 1, 0.0), 1.0);
            bright(&x[..x.len().min((0.08 * FS) as usize)])
        };
        let (lo, hi) = (at(0.0), at(1.0));
        assert!((hi / lo).ln().abs() > 0.1, "{id:?}: {lo} {hi}");
    }
}

#[test]
fn every_setting_stays_under_full_scale() {
    for id in ALL {
        for (name, k, _) in settings(id) {
            let x = run_hit(build(id, knobs(id, k), 1.0, 1, 0.0), 3.0);
            let pk = x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
            assert!(pk < 1.0 && pk > 0.05, "{id:?} {name}: {pk}");
        }
    }
}

#[test]
fn the_kick_sits_low_and_the_hat_high() {
    let z = |id| {
        zcr(&run_hit(
            build(id, knobs(id, settings(id)[0].1), 1.0, 1, 0.0),
            1.0,
        ))
    };
    assert!(z(Id::VoxKick) < 1500.0 && z(Id::VoxHat) > 6000.0);
}
