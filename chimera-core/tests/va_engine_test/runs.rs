// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// SYNC's master stops at 7 kHz (ADR 0118): asked for 8.4 kHz it plays
/// 7 kHz, as a master asked for 9.9 kHz does (the same bits), so the synced
/// wave repeats every 48 samples (7 master cycles, to the phase's f32
/// rounding); a pitch rising through the ceiling stays finite, peak-safe
/// and click-free against the two held. SOFT SYNC's master stops there
/// too (ADR 0161), its wave repeating every 96 (14 master cycles, two a
/// turn and back).
#[test]
fn sync_master_stops_at_its_ceiling() {
    ceiling_holds(VaMode::Sync, 48);
    ceiling_holds(VaMode::SoftSync, 96);
}

fn ceiling_holds(mode: VaMode, lag: usize) {
    // CRSE2 +24: the slave sits at the oscillators' own top in both asks,
    // so only the master's ceiling is under test
    let base = VaParams {
        mode,
        coarse: [0, 24],
        ..sine()
    };
    // C8 is 4186 Hz: +1200 cents asks 8.4 kHz, +1500 cents 9.9 kHz
    let at = |cents: f32| {
        with_engine(|e| {
            let mut p = base;
            e.set_pitch(cents);
            e.hold();
            e.note_on(108, &p, part(0), SR);
            run(e, &mut p, AT, |_, _| {})
        })
    };
    let (y, z) = (at(1200.0), at(1500.0));
    assert_eq!(y, z, "{mode:?}: both at the ceiling");
    let tail = &y[y.len() - 4 * B..];
    let period = (lag..tail.len())
        .map(|n| (tail[n] - tail[n - lag]).abs())
        .fold(0.0f32, f32::max);
    println!("{mode:?} master at the ceiling: |y[n] − y[n − {lag}]| ≤ {period:.1e}");
    assert!(period <= 1e-5, "{period}");
    // rising through the ceiling, a block at a time
    let held: Vec<_> = [0.0, 1200.0].map(at).into();
    let y = with_engine(|e| {
        let mut p = base;
        e.hold();
        e.note_on(108, &p, part(0), SR);
        let mut y = Vec::new();
        for b in 0..2 * AT {
            e.set_pitch(1200.0 * (b as f32 / AT as f32).min(1.0));
            y.extend(run(e, &mut p, 1, |_, _| {}));
        }
        y
    });
    assert!(y.iter().all(|v| v.is_finite()));
    let pk = peak(&y) * VA_CHAIN_GAIN;
    let (d, lim) = click(&y, &held);
    println!(
        "{mode:?} rising through 7 kHz: peak {pk:.3}, Δ² {d:.3e} / limit {lim:.3e} ({:.0}%)",
        100.0 * d / lim
    );
    assert!(pk <= 0.95, "{pk}");
    assert!(d <= lim, "{d} > {lim}");
}

/// A block starts two runs an oscillator at most (one WAVE segment
/// crossing, ADR 0118): WAVE jumped to a random target every block, in every
/// MODE, from every segment (the jumps from the third segment down are the
/// ones whose rounding could reach past ⅓).
#[test]
fn a_block_never_starts_a_third_run() {
    let mut x = 0x2545_F491u32;
    let mut uni = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as f32 / u32::MAX as f32
    };
    let mut most = 0u8;
    for mode in VaMode::ALL {
        with_engine(|e| {
            let mut p = VaParams { mode, ..sine() };
            e.hold();
            e.note_on(A4, &p, part(0), SR);
            for b in 0..600 {
                // every other block from high in the third segment
                p.wave = if b % 2 == 0 {
                    [0.7 + 0.3 * uni(), 0.7 + 0.3 * uni()]
                } else {
                    [uni(), uni()]
                };
                p.shape = [uni(), uni()];
                run(e, &mut p, 1, |_, _| {});
                let r = e.runs();
                assert!(r[0] <= 2 && r[1] <= 2, "{mode:?} block {b}: {r:?} runs");
                most = most.max(r[0].max(r[1]));
            }
        });
    }
    println!("most runs in a block: {most}");
    assert_eq!(most, 2, "the drive crosses an edge");
    // the oscillator itself, handed ramps across both edges in one block
    // (past the engine's reach): still two runs, the second to the end
    for (w0, w1) in [(0.05f32, 0.95f32), (0.95, 0.05), (0.0, 1.0), (1.0, 0.0)] {
        let mut o = VarOsc::NEW;
        o.prepare(SR as f32);
        let r = Ramps {
            inc: (0.01, 0.0),
            wave: (w0, (w1 - w0) / B as f32),
            shape: (0.3, 0.0),
        };
        let (mut out, mut mk) = ([0.0f32; B], [[NO_WRAP; 2]; B]);
        o.begin(&r, B);
        let mut jit = WrapJitter::NONE;
        o.render::<B, false, false, false, false>(
            &mut out,
            &mut mk,
            &r,
            &mut jit,
            &mut || WrapJitter::NONE,
            &ZEROS,
            (0.0, 0.0),
        );
        assert_eq!(o.runs(), 2, "{w0} → {w1}");
        assert!(
            out.iter().all(|v| v.is_finite() && v.abs() < 1.0),
            "{w0} → {w1}"
        );
    }
}

#[test]
fn the_duck_is_two_blocks_each_way() {
    let g_down = |j: usize| 0.5 * (1.0 + (std::f64::consts::PI * (j + 1) as f64 / 128.0).cos());
    let (mut viol, mut slack) = (0, f64::MAX);
    for (m0, m1) in PAIRS {
        let base = pair_base(m0, m1);
        let steady = [m0, m1]
            .iter()
            .map(|&m| peak(&held(A4, VaParams { mode: m, ..base }, 2 * AT)[2 * B..]))
            .fold(0.0f32, f32::max) as f64;
        with_engine(|e| {
            let mut p = VaParams { mode: m0, ..base };
            e.hold();
            e.note_on(A4, &p, part(0), SR);
            run(e, &mut p, AT, |_, _| {});
            p.mode = m1;
            let mut y = Vec::new();
            for b in 0..4 {
                y.extend(run(e, &mut p, 1, |_, _| {}));
                let want = if b < 1 { m0 } else { m1 };
                assert_eq!(e.mode(), want, "{m0:?} → {m1:?} after block {b}");
            }
            for (j, &v) in y.iter().enumerate() {
                let g = if j < 128 {
                    g_down(j)
                } else {
                    1.0 - g_down(j - 128)
                };
                // the margin under the bound plus its absolute tolerance
                slack = slack.min(g * steady + 1e-6 - f64::from(v.abs()));
                if f64::from(v.abs()) > g * steady + 1e-6 {
                    viol += 1;
                    println!("{m0:?} → {m1:?} sample {j}: {v} > {}", g * steady);
                }
            }
        });
    }
    println!("least margin under the duck's bound + 1e-6: {slack:.2e} (of 1e-6 tolerance)");
    assert_eq!(viol, 0);
}
