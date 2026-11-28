// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn every_knob_is_audible() {
    let base = VaParams {
        wave: [0.3, 0.7],
        shape: [0.3; 2],
        amount: 0.3,
        sub: 0.3,
        stability: 1.0,
        ..VaParams::default()
    };
    let cases: [(&str, VaParams, Set, (f32, f32)); 18] = [
        ("WAVE1", base, |p, v| p.wave[0] = v, (0.0, 1.0)),
        ("WAVE2", base, |p, v| p.wave[1] = v, (0.0, 1.0)),
        ("SUB", base, |p, v| p.sub = v, (0.0, 1.0)),
        ("STAB", base, |p, v| p.stability = v, (0.0, 1.0)),
        ("FINE1", base, |p, v| p.fine[0] = v, (-100.0, 100.0)),
        ("FINE2", base, |p, v| p.fine[1] = v, (-100.0, 100.0)),
        ("SHAPE1", base, |p, v| p.shape[0] = v, (0.0, 1.0)),
        ("SHAPE2", base, |p, v| p.shape[1] = v, (0.0, 1.0)),
        ("AMOUNT Mix", base, |p, v| p.amount = v, (0.0, 1.0)),
        (
            "AMOUNT Sync",
            VaParams {
                mode: VaMode::Sync,
                coarse: [0, 7],
                ..base
            },
            |p, v| p.amount = v,
            (0.0, 1.0),
        ),
        (
            "AMOUNT Ring",
            VaParams {
                mode: VaMode::Ring,
                fine: [0.0, 6.0],
                ..base
            },
            |p, v| p.amount = v,
            (0.0, 1.0),
        ),
        (
            "AMOUNT Xor",
            VaParams {
                mode: VaMode::Xor,
                fine: [0.0, 6.0],
                ..base
            },
            |p, v| p.amount = v,
            (0.0, 1.0),
        ),
        (
            "AMOUNT Am",
            VaParams {
                mode: VaMode::Am,
                ..base
            },
            |p, v| p.amount = v,
            (0.0, 1.0),
        ),
        (
            "AMOUNT Phase",
            VaParams {
                mode: VaMode::Phase,
                ..base
            },
            |p, v| p.amount = v,
            (0.0, 1.0),
        ),
        (
            "AMOUNT Fm",
            VaParams {
                mode: VaMode::Fm,
                ..base
            },
            |p, v| p.amount = v,
            (0.0, 1.0),
        ),
        (
            "AMOUNT LoopFm",
            VaParams {
                mode: VaMode::LoopFm,
                ..base
            },
            |p, v| p.amount = v,
            (0.0, 1.0),
        ),
        (
            "AMOUNT Max",
            VaParams {
                mode: VaMode::Max,
                ..base
            },
            |p, v| p.amount = v,
            (0.0, 1.0),
        ),
        (
            "AMOUNT SoftSync",
            VaParams {
                mode: VaMode::SoftSync,
                coarse: [0, 7],
                ..base
            },
            |p, v| p.amount = v,
            (0.0, 1.0),
        ),
    ];
    for (name, base, knob, (lo, hi)) in cases {
        let at = |v| take(A4, base, 750, |_, p| knob(p, v));
        let (y0, y1) = (at(lo), at(hi));
        let diff: Vec<f32> = y0.iter().zip(&y1).map(|(a, b)| a - b).collect();
        let r = rms(&diff) / rms(&y0);
        println!("{name}: rms(y0 − y1)/rms(y0) {r:.3}");
        assert!(r >= 0.1, "{name}: {r}");
    }
}

#[test]
fn ring_gain_is_continuous() {
    with_engine(|e| {
        let mut p = VaParams {
            mode: VaMode::Ring,
            amount: 1.0,
            wave: [1.0; 2],
            // OSC 2's narrow pulse makes the cap bind
            shape: [0.6, 1.0],
            ..VaParams::default()
        };
        e.hold();
        e.note_on(A4, &p, part(0), SR);
        let mut last: Option<[f32; 2]> = None;
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for b in 0..SWEEP_LEN {
            run(e, &mut p, 1, |_, p| p.shape[0] = ramp_at(b, 0.6, 1.0));
            let k = e.ring_k();
            if let Some(l) = last {
                assert_eq!(k[0], l[1], "block {b}");
            }
            (lo, hi) = (lo.min(k[1]), hi.max(k[1]));
            last = Some(k);
        }
        println!("k {lo:.4} … {hi:.4}");
        assert!(hi - lo > 0.1, "the cap never moved: {lo} {hi}");
    });
}

#[test]
fn xor_of_identical_oscillators_is_silent() {
    let base = VaParams {
        mode: VaMode::Xor,
        amount: 1.0,
        ..VaParams::default()
    };
    let r = rms(&held(A4, base, 200));
    println!("rms {r:.2e}");
    assert!(r < 1e-3, "{r}");
}

#[test]
fn peak_safe_everywhere() {
    let mut worst = (0.0f32, String::new());
    for note in [C2, C6] {
        for mode in VaMode::ALL {
            for amount in [0.0, 0.5, 1.0] {
                // 0.2222 is the sub mix's worst point
                for sub in [0.0, 0.2222, 0.5, 1.0] {
                    for w in ANCHORS {
                        for s in [0.0, 1.0] {
                            let base = VaParams {
                                wave: [w; 2],
                                shape: [s; 2],
                                mode,
                                amount,
                                sub,
                                ..VaParams::default()
                            };
                            let pk = peak(&held(note, base, 188));
                            let at = format!(
                                "note {note} {mode:?} x {amount} SUB {sub} WAVE {w:.3} SHAPE {s}"
                            );
                            assert!(pk <= 0.95, "{at}: {pk}");
                            if pk > worst.0 {
                                worst = (pk, at);
                            }
                        }
                    }
                }
            }
        }
    }
    println!(
        "peak {:.4} (limit 0.95, margin {:.4}) at {}",
        worst.0,
        0.95 - worst.0,
        worst.1
    );
}
