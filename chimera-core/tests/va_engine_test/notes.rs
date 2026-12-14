// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn a_restrike_keeps_phase() {
    for again in [A4, C5] {
        let base = sine();
        let y = with_engine(|e| {
            let mut p = base;
            e.hold();
            e.note_on(A4, &p, part(0), SR);
            let mut y = run(e, &mut p, 75, |_, _| {});
            let before = e.osc_phase();
            e.note_on(again, &p, part(0), SR);
            let after = e.osc_phase();
            for k in 0..2 {
                assert!(
                    (after[k] - before[k]).abs() <= 1e-6,
                    "osc {k}: {} vs {}",
                    after[k],
                    before[k]
                );
            }
            y.extend(run(e, &mut p, 75, |_, _| {}));
            y
        });
        let held: Vec<_> = [A4, again].iter().map(|&n| held(n, base, 150)).collect();
        if again == A4 {
            assert_eq!(y, held[0], "a re-strike changed the render");
        }
        let (d, lim) = click(&y, &held);
        println!("re-strike on {again}: Δ² {d:.3e} / limit {lim:.3e}");
        assert!(d <= lim, "{again}: {d} > {lim}");
    }
}

#[test]
fn stab_one_resets_an_idle_engine() {
    let base = VaParams::default();
    let a = take_on((0, 0), |_| {}, A4, base, 375, |_, _| {});
    let b = take_on((3, 5), |_| {}, A4, base, 375, |_, _| {});
    assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
}

#[test]
fn sub_follows_osc1_tracked() {
    let base = VaParams {
        wave: [0.0; 2],
        amount: 0.0,
        stability: 0.0,
        ..VaParams::default()
    };
    let blocks = (1 << 17) / B + 1;
    let y0 = held(C7, base, blocks);
    let y1 = held(C7, VaParams { sub: 1.0, ..base }, blocks);
    let s: Vec<f32> = y0
        .iter()
        .zip(&y1)
        .map(|(c, o)| 2f32.sqrt() * o - c)
        .collect();
    let f1 = peak_hz(&y0, SR as f32, hz_of(C7, 0.0));
    let fs = peak_hz(&s, SR as f32, (0.5 * f1) as f32);
    let c = 1200.0 * (2.0 * fs / f1).log2();
    println!(
        "OSC 1 {f1:.3} Hz ({:+.2} cents), sub {fs:.3} Hz: {c:+.4} cents off half",
        1200.0 * (f1 / f64::from(hz_of(C7, 0.0))).log2()
    );
    assert!(c.abs() <= 0.5, "{c}");
}

#[test]
fn steal_glide_glides() {
    with_engine(|e| {
        let mut p = VaParams::default();
        e.hold();
        e.note_on(A4 + 12, &p, part(0), SR);
        run(e, &mut p, 4, |_, _| {});
        e.glide_on(A4, &p, part(0), (SR, 0.1));
        assert!((e.slide() - 2.0).abs() < 1e-6, "{}", e.slide());
        let mut hit = None;
        for b in 1..=2000 {
            run(e, &mut p, 1, |_, _| {});
            if hit.is_none() && e.slide().log2() <= 1.0 - 0.632 {
                hit = Some(b);
            }
        }
        let want = 0.1 * SR as f32 / B as f32;
        println!("63 % at block {hit:?} (want {want})");
        assert!((hit.unwrap() as f32 - want).abs() <= 1.0, "{hit:?}");
        assert_eq!(e.slide(), 1.0);
    });
}

#[test]
fn bills_follow_the_mode() {
    // AM 630 with its product corrected (private #660, ADR 0321); MIX 510 and FM
    // 590 from the 0.4 unit's top voices (ADR 0343). A voice is billed its
    // lowest notes', the climb to these by its note (ADR 0405).
    let bills = [510, 550, 540, 550, 540, 590, 630, 550, 480, 610, 590];
    assert!(VaEngine::mode_cost(VaMode::Sync) > VaEngine::mode_cost(VaMode::Mix));
    for (mode, bill) in VaMode::ALL.into_iter().zip(bills) {
        assert_eq!(VaEngine::top_cost(mode), Cost(bill), "{mode:?}");
        assert!(
            VaEngine::mode_cost(mode) < VaEngine::top_cost(mode),
            "{mode:?}"
        );
        let p = VaParams {
            mode,
            ..VaParams::default()
        };
        assert_eq!(VaEngine::cost(&p), VaEngine::mode_cost(mode));
        with_engine(|e| {
            assert_eq!(e.playing_cost(), None);
            e.note_on(A4, &p, part(0), SR);
            assert_eq!(e.playing_cost(), Some(VaEngine::mode_cost(e.mode())));
            assert_eq!(e.mode(), mode);
        });
    }
}

#[test]
fn midi_extremes_stay_finite() {
    let cases: [(u8, i8, f32, f32); 2] = [(127, 24, 2400.0, 100.0), (0, -24, 0.0, 0.0)];
    for (note, crse, pitch, fine) in cases {
        for mode in VaMode::ALL {
            let base = VaParams {
                coarse: [crse; 2],
                fine: [fine; 2],
                mode,
                sub: 0.5,
                ..VaParams::default()
            };
            let y = with_engine(|e| {
                let mut p = base;
                e.set_pitch(pitch);
                e.note_on(note, &p, part(0), SR);
                run(e, &mut p, 750, |_, _| {})
            });
            let at = format!("note {note} CRSE {crse} pitch {pitch} {mode:?}");
            assert!(y.iter().all(|v| v.is_finite()), "{at}");
            assert!(peak(&y) <= 0.95, "{at}: {}", peak(&y));
            assert!(rms(&y) > 1e-3, "{at}: {}", rms(&y));
        }
    }
}

#[test]
fn out_of_range_values_clamp() {
    let nan = f32::NAN;
    let mut n = 0;
    for wave in [1.7, -0.3, nan] {
        for shape in [-0.4, 1.9, nan] {
            for stability in [-1.0, 2.0, nan] {
                for mode in VaMode::ALL {
                    let base = VaParams {
                        wave: [wave; 2],
                        shape: [shape; 2],
                        amount: 2.0,
                        sub: 3.0,
                        stability,
                        fine: [nan, 400.0],
                        mode,
                        ..VaParams::default()
                    };
                    let y = held(A4, base, 40);
                    let at = format!("wave {wave} shape {shape} stab {stability} {mode:?}");
                    assert!(y.iter().all(|v| v.is_finite()), "{at}");
                    assert!(peak(&y) <= 0.95, "{at}: {}", peak(&y));
                    n += 1;
                }
            }
        }
    }
    assert_eq!(n, 297);
}
