// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The modes the knobs sweep in, each with OSC 2 apart from OSC 1.
fn apart() -> [(VaMode, VaParams); 3] {
    [
        (
            VaMode::Mix,
            VaParams {
                fine: [0.0, 6.0],
                ..sine()
            },
        ),
        (
            VaMode::Ring,
            VaParams {
                mode: VaMode::Ring,
                fine: [0.0, 6.0],
                ..sine()
            },
        ),
        (
            VaMode::Sync,
            VaParams {
                mode: VaMode::Sync,
                coarse: [0, 7],
                ..sine()
            },
        ),
    ]
}
type Knob = (&'static str, Set, (f32, f32));

const SWEPT: [Knob; 6] = [
    ("AMOUNT", |p, v| p.amount = v, (0.0, 1.0)),
    ("STAB", |p, v| p.stability = v, (0.0, 1.0)),
    ("FINE1", |p, v| p.fine[0] = v, (-100.0, 100.0)),
    ("FINE2", |p, v| p.fine[1] = v, (-100.0, 100.0)),
    ("SHAPE1", |p, v| p.shape[0] = v, (0.0, 1.0)),
    ("SHAPE2", |p, v| p.shape[1] = v, (0.0, 1.0)),
];

#[test]
fn knobs_sweep_without_clicks() {
    let mut worst = (0.0f64, String::new());
    for (name, knob, range) in SWEPT {
        for (mode, base) in apart() {
            let (swept, held) = sweep(A4, base, knob, range);
            let (d, lim) = click(&swept, &held);
            println!(
                "{name} in {mode:?}: Δ² {d:.3e} / limit {lim:.3e} ({:.0}%)",
                100.0 * d / lim
            );
            assert!(d <= lim, "{name} in {mode:?}: {d} > {lim}");
            if d / lim > worst.0 {
                worst = (d / lim, format!("{name} in {mode:?}"));
            }
        }
    }
    println!("worst {:.0}% of the limit at {}", 100.0 * worst.0, worst.1);
}

#[test]
fn sub_ramps_per_sample() {
    let c = held(A4, sine(), SWEEP_LEN);
    let one = held(A4, VaParams { sub: 1.0, ..sine() }, SWEEP_LEN);
    let s: Vec<f32> = c
        .iter()
        .zip(&one)
        .map(|(c, o)| 2f32.sqrt() * o - c)
        .collect();
    let y = take(A4, sine(), SWEEP_LEN, |b, p| p.sub = ramp_at(b, 0.0, 1.0));
    let mut err = 0.0f32;
    for (n, &v) in y.iter().enumerate() {
        let (b, i) = (n / B, n % B);
        let ft = (ramp_at(b.saturating_sub(1), 0.0, 1.0), ramp_at(b, 0.0, 1.0));
        let ft = if b == 0 { (ft.1, ft.1) } else { ft };
        let sub = at(ft.0, step_of(ft, B), i);
        err = err.max((v - with_sub(c[n], s[n], sub)).abs());
    }
    println!("max |y − with_sub| {err:.2e}");
    assert!(err <= 1e-6, "{err}");
}

#[test]
fn the_click_rule_catches_a_step() {
    let (mut swept, held) = sweep(A4, apart()[0].1, SWEPT[0].1, SWEPT[0].2);
    for v in &mut swept[2000..] {
        *v += 0.002;
    }
    let (d, lim) = click(&swept, &held);
    println!("stepped: Δ² {d:.3e} vs limit {lim:.3e}");
    assert!(d > lim, "{d} <= {lim}");
}
