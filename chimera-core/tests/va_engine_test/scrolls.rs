// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn mode_scrolled_every_block_settles() {
    // Ten, as the duck swaps at blocks 1, 5, 9, ...: only the odd places
    // play, so LOOPFM and SOFT SYNC sit at odd ones.
    scrolled_settles(&[
        VaMode::Mix,
        VaMode::LoopFm,
        VaMode::Ring,
        VaMode::Fm,
        VaMode::Am,
        VaMode::Max,
        VaMode::Xor,
        VaMode::SoftSync,
        VaMode::Bits,
        VaMode::Am,
    ]);
}

/// private #670: scrolls that land SYNC at a swap on a free-running slave (they
/// read 338%, 175% and 257% of the click rule): the slave starts on the
/// master's synced phase, so its first reset never jumps under the duck.
#[test]
fn mode_scrolled_into_sync_settles() {
    use VaMode::*;
    for scroll in [
        &[Am, SoftSync, Sync][..],
        &[Phase, Mix, Sync],
        &[LoopFm, SoftSync, Phase, Mix, Sync],
    ] {
        scrolled_settles(scroll);
    }
}

fn scrolled_settles(scroll: &[VaMode]) {
    let base = pair_base(VaMode::Sync, VaMode::Mix);
    let mut modes = Vec::new();
    let y = with_engine(|e| {
        let mut p = base;
        e.hold();
        e.note_on(A4, &p, part(0), SR);
        let y = run(e, &mut p, 60, |b, p| {
            p.mode = if b < 40 {
                scroll[b % scroll.len()]
            } else {
                VaMode::Ring
            };
        });
        // replayed for mode() after each block
        let mut p = base;
        with_engine(|f| {
            f.hold();
            f.note_on(A4, &p, part(0), SR);
            for b in 0..60 {
                run(f, &mut p, 1, |_, p| {
                    p.mode = if b < 40 {
                        scroll[b % scroll.len()]
                    } else {
                        VaMode::Ring
                    };
                });
                modes.push(f.mode());
            }
        });
        y
    });
    let held: Vec<_> = scroll
        .iter()
        .map(|&m| held(A4, VaParams { mode: m, ..base }, 60))
        .collect();
    let (d, lim) = click(&y, &held);
    println!(
        "scrolled: Δ² {d:.3e} / limit {lim:.3e} ({:.0}%)",
        100.0 * d / lim
    );
    assert!(d <= lim, "{d} > {lim}");
    // the last change is at block 39 → 40; within 4 blocks of it
    let settled = (40..60)
        .find(|&b| modes[b..].iter().all(|&m| m == VaMode::Ring))
        .unwrap();
    println!("Ring from block {settled}");
    assert!(settled < 40 + 4, "{settled}");
}
