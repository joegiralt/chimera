// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn every_anchor_in_tune_at_a4() {
    let blocks = (1 << 17) / B;
    for w in ANCHORS {
        let base = VaParams {
            wave: [w; 2],
            amount: 0.0,
            ..sine()
        };
        let f = peak_hz(&held(A4, base, blocks), SR as f32, 440.0);
        let c = 1200.0 * (f / 440.0).log2();
        println!("WAVE {w:.3}: {f:.4} Hz ({c:+.4} cents)");
        assert!(c.abs() <= 1.0, "WAVE {w}: {c} cents");
    }
}

/// Corrected and uncorrected alias of `base` at `note`, masking `f0s`.
fn gate(note: u8, base: VaParams, f0s: &[f32]) -> (f64, f64) {
    let on = alias_db(&held(note, base, GATE_BLOCKS), SR as f32, f0s);
    let y = take_on(
        (0, 0),
        |e| e.uncorrected(),
        note,
        base,
        GATE_BLOCKS,
        |_, _| {},
    );
    (on, alias_db(&y, SR as f32, f0s))
}

#[test]
fn alias_gate_in_mix_and_sync() {
    let f0 = hz_of(C6, 0.0);
    let mut worst = (f64::MIN, String::new());
    for mode in [VaMode::Mix, VaMode::Sync] {
        for x in GRID {
            for s in [0.0, 0.5, 1.0] {
                let base = VaParams {
                    wave: [x; 2],
                    shape: [s; 2],
                    mode,
                    coarse: [0, if mode == VaMode::Sync { 7 } else { 0 }],
                    ..sine()
                };
                let (on, off) = gate(C6, base, &[f0]);
                let at = format!("{mode:?} WAVE {x:.3} SHAPE {s}");
                println!("{at}: {on:.1} dB (Off {off:.1})");
                assert!(on <= -45.0, "{at}: {on}");
                assert!(off <= -60.0 || on <= off - 12.0, "{at}: {on} vs {off}");
                if on > worst.0 {
                    worst = (on, at);
                }
            }
        }
    }
    for x in GRID {
        for s in [0.0, 0.5, 1.0] {
            let base = VaParams {
                wave: [x; 2],
                shape: [s; 2],
                sub: 1.0,
                ..sine()
            };
            let on = alias_db(&held(C6, base, GATE_BLOCKS), SR as f32, &[0.5 * f0]);
            let at = format!("Mix SUB 1 WAVE {x:.3} SHAPE {s}");
            println!("{at}: {on:.1} dB");
            assert!(on <= -45.0, "{at}: {on}");
            if on > worst.0 {
                worst = (on, at);
            }
        }
    }
    println!("worst {:.2} dB at {}", worst.0, worst.1);
}

#[test]
fn ring_gate_detuned_at_c5() {
    let f1 = hz_of(C5, 0.0);
    let mut worst = (f64::MIN, String::new());
    for crse in [0i8, 12] {
        let f2 = hz_of(C5, f32::from(crse) * 100.0 + 6.0);
        for w1 in GRID {
            for w2 in [w1, 1.0 / 3.0] {
                for s in [0.0, 0.5] {
                    for x in [0.5, 1.0] {
                        let base = VaParams {
                            wave: [w1, w2],
                            shape: [s; 2],
                            mode: VaMode::Ring,
                            amount: x,
                            fine: [0.0, 6.0],
                            coarse: [0, crse],
                            ..sine()
                        };
                        let db = alias_db_lattice(&held(C5, base, GATE_BLOCKS), SR as f32, f1, f2);
                        let at = format!("CRSE2 {crse} WAVE {w1:.3}/{w2:.3} SHAPE {s} x {x}");
                        println!("{at}: {db:.1} dB");
                        assert!(db <= -45.0, "{at}: {db}");
                        if db > worst.0 {
                            worst = (db, at);
                        }
                    }
                }
            }
        }
    }
    println!("worst {:.2} dB at {}", worst.0, worst.1);
}
