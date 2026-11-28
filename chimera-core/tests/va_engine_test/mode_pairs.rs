// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn mode_changes_never_click() {
    let mut worst = (0.0f64, String::new());
    for note in [A4, A3] {
        for (m0, m1) in PAIRS {
            let base = pair_base(m0, m1);
            let y = take(note, base, 2 * AT, |b, p| {
                p.mode = if b < AT { m0 } else { m1 }
            });
            let held: Vec<_> = [m0, m1]
                .iter()
                .map(|&m| held(note, VaParams { mode: m, ..base }, 2 * AT))
                .collect();
            let (d, lim) = click(&y, &held);
            let at = format!("note {note} {m0:?} → {m1:?}");
            println!(
                "{at}: Δ² {d:.3e} / limit {lim:.3e} ({:.0}%)",
                100.0 * d / lim
            );
            assert!(d <= lim, "{at}: {d} > {lim}");
            if d / lim > worst.0 {
                worst = (d / lim, at);
            }
        }
    }
    println!("worst {:.0}% of the limit at {}", 100.0 * worst.0, worst.1);
}

/// WAVE's ramp crosses one segment edge a block at most, the rest carried
/// into the next (ADR 0118): a jump end to end lands in two blocks, passing
/// through the middle segment; driven end to end every block it swings
/// between the ends' reach. Neither clicks against the anchors held, and a
/// drive that stops lands within two blocks.
#[test]
fn wave_driven_end_to_end_lands_in_two_blocks_without_a_click() {
    let mid = |v: f32| (1.0 / 3.0..2.0 / 3.0).contains(&v);
    let mut worst = (0.0f64, String::new());
    for note in [A4, A3] {
        for k in 0..2 {
            let base = VaParams {
                amount: k as f32,
                ..sine()
            };
            let anchors: Vec<_> = ANCHORS
                .iter()
                .map(|&w| {
                    let mut p = base;
                    p.wave[k] = w;
                    held(note, p, 2 * AT)
                })
                .collect();
            for (w0, w1) in [(0.0, 1.0), (1.0, 0.0)] {
                // the jump: through the middle segment, then home
                with_engine(|e| {
                    let mut p = base;
                    p.wave[k] = w0;
                    e.hold();
                    e.note_on(note, &p, part(0), SR);
                    run(e, &mut p, AT, |_, _| {});
                    p.wave[k] = w1;
                    run(e, &mut p, 1, |_, _| {});
                    let first = e.wave_now()[k].unwrap();
                    assert!(mid(first), "{w0} → {w1}: block 1 at {first}");
                    run(e, &mut p, 1, |_, _| {});
                    assert_eq!(e.wave_now()[k], Some(w1), "{w0} → {w1}: block 2");
                });
                let y = take(note, base, 2 * AT, |b, p| {
                    p.wave[k] = if b < AT { w0 } else { w1 }
                });
                let (d, lim) = click(&y, &anchors);
                let at = format!("note {note} WAVE{} {w0} → {w1}", k + 1);
                println!(
                    "{at}: Δ² {d:.3e} / limit {lim:.3e} ({:.0}%)",
                    100.0 * d / lim
                );
                assert!(d <= lim, "{at}: {d} > {lim}");
                if d / lim > worst.0 {
                    worst = (d / lim, at);
                }
            }
            // driven end to end every block, then held at 1
            let drive = |b: usize| {
                if b < AT {
                    0.0
                } else if b < 2 * AT {
                    (b % 2) as f32
                } else {
                    1.0
                }
            };
            with_engine(|e| {
                let mut p = base;
                e.hold();
                e.note_on(note, &p, part(0), SR);
                for b in 0..2 * AT + 2 {
                    p.wave[k] = drive(b);
                    run(e, &mut p, 1, |_, _| {});
                    if (AT..2 * AT).contains(&b) {
                        let v = e.wave_now()[k].unwrap();
                        assert!(v == 0.0 || mid(v), "block {b}: {v}");
                    }
                }
                assert_eq!(
                    e.wave_now()[k],
                    Some(1.0),
                    "the drive stops: home in 2 blocks"
                );
            });
            let y = take(note, base, 3 * AT, |b, p| p.wave[k] = drive(b));
            let (d, lim) = click(&y, &anchors);
            let at = format!("note {note} WAVE{} every block", k + 1);
            println!(
                "{at}: Δ² {d:.3e} / limit {lim:.3e} ({:.0}%)",
                100.0 * d / lim
            );
            assert!(d <= lim, "{at}: {d} > {lim}");
            if d / lim > worst.0 {
                worst = (d / lim, at);
            }
        }
    }
    println!("worst {:.0}% of the limit at {}", 100.0 * worst.0, worst.1);
}
