// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ---- RING (private #449) ----

/// RING where the oscillators' steps meet or pass each other (ADR 0359):
/// −45 dB everywhere, phase-locked (CRSE2 0 and 12, FINE2 0), at the just
/// fifth and detuned, at BLEND ½ and 1, SHAPE 0.
#[test]
fn ring_alias_gate() {
    let mut worst = (f64::MIN, String::new());
    let mut fails = Vec::new();
    for note in [C5, C6] {
        for (crse, fine, ratio) in [
            (0i8, 0.0, 1.0),
            (0, 6.0, 2f32.powf(6.0 / 1200.0)),
            (7, 1.955, 1.5),
            (12, 0.0, 2.0),
        ] {
            for w1 in ANCHORS {
                for w2 in ANCHORS {
                    for blend in [0.5, 1.0] {
                        for shape in [0.0, 0.75] {
                            let base = VaParams {
                                mode: VaMode::Ring,
                                amount: blend,
                                wave: [w1, w2],
                                shape: [shape; 2],
                                coarse: [0, crse],
                                fine: [0.0, fine],
                                ..sine()
                            };
                            let fc = hz_of(note);
                            let y = held(note, base, GATE_BLOCKS);
                            let on = alias_db_lattice(&y, SR as f32, fc, fc * ratio);
                            let at =
                                format!("{note} {crse:+} {fine} {w1:.3} {w2:.3} {blend} {shape}");
                            println!("ring: {at}: {on:.1}");
                            if on > -45.0 && shape == 0.0 {
                                fails.push(format!("{at}: {on:.1}"));
                            }
                            if on > worst.0 && shape == 0.0 {
                                worst = (on, at);
                            }
                        }
                    }
                }
            }
        }
    }
    println!("ring worst {:.1} dB at {}", worst.0, worst.1);
    assert!(fails.is_empty(), "{fails:#?}");
}
