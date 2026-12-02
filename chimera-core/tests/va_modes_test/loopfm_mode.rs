// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const R_RMS: f64 = 0.2;
const TWO_THIRDS: f32 = 2.0 / 3.0;

/// Sines' path (WAVE is the loop's scale here, not a shape), STAB 1, no
/// sub.
fn loopfm(amount: f32, wave: f32) -> VaParams {
    VaParams {
        mode: VaMode::LoopFm,
        amount,
        wave: [wave; 2],
        ..sine()
    }
}

/// The paper's `b0` for feedback `b` (eq. 26), `−b/(1 + √(1 − b²))`.
fn b0_of(b: f32) -> f32 {
    -b / (1.0 + (1.0 - b * b).sqrt())
}

/// The paper's recursion (eq. 11) at 16× the rate, A2, B = 0.5: one
/// period of its real part has the closed form's shape.
#[test]
fn loopfm_matches_the_recursion() {
    let (fs, f0, b) = (16.0 * f64::from(SR), 110.0f64, 0.5f64);
    let w0 = std::f64::consts::TAU * f0;
    let wc = w0 / (1.0 - b * b).sqrt();
    let t = 1.0 / fs;
    let n = (fs / f0).round() as usize;
    let (mut re, mut im) = (1.0f64, 0.0f64);
    let mut rec = Vec::with_capacity(n);
    for _ in 0..n {
        rec.push(re);
        let (s, c) = ((wc + b * wc * re) * t).sin_cos();
        (re, im) = (re * c - im * s, re * s + im * c);
    }
    let b0 = f64::from(b0_of(b as f32));
    let s = R_RMS * 2f64.sqrt() / (1.0 - b0 * b0).sqrt();
    let rec_rms = (rec.iter().map(|v| (v - b0).powi(2)).sum::<f64>() / n as f64).sqrt();
    let mut best = f64::MAX;
    // the unit delay detunes the recursion a hair: align phase and period
    for dp in -20..=20 {
        for dn in -10..=10 {
            let off = f64::from(dp) * 5e-4;
            let len = n as f64 * (1.0 + f64::from(dn) * 2e-4);
            let err: f64 = (0..n)
                .map(|i| {
                    let ph = (i as f64 / len + off).rem_euclid(1.0) as f32;
                    let cf = f64::from(lbfm(ph, b0 as f32)) / s + b0;
                    (rec[i] - cf).powi(2)
                })
                .sum();
            best = best.min((err / n as f64).sqrt() / rec_rms);
        }
    }
    println!("closed form vs recursion: {:.3} % RMS", 100.0 * best);
    assert!(best <= 0.01, "{best}");
}

#[test]
fn loopfm_stays_in_tune() {
    let f0 = hz_of(A4);
    for blend in [0.0, 0.5, 1.0] {
        for wave in [0.0, TWO_THIRDS, 1.0] {
            let y = held(A4, loopfm(blend, wave), PITCH_BLOCKS);
            let f = peak_hz(&y, SR as f32, f0);
            let cents = 1200.0 * (f / f64::from(f0)).log2();
            println!("LOOPFM BLEND {blend} WAVE {wave:.2}: {f:.3} Hz ({cents:+.3} cents)");
            assert!(cents.abs() <= 1.0, "BLEND {blend} WAVE {wave}: {cents}");
        }
    }
}

/// One oscillator over 40 whole periods (100 samples each).
fn one_osc(b0: f32) -> Vec<f32> {
    const N: usize = 4000;
    let mut out = [0.0f32; N];
    let mut mk = [[0.0f32; 2]; N];
    let (mut ph, mut jit) = (0.0f32, WrapJitter::NONE);
    render_loop::<N, false>(
        &mut ph,
        (b0, 0.0),
        (0.01, 0.0),
        &mut out,
        &mut mk,
        &mut jit,
        &mut || WrapJitter::NONE,
    );
    out.to_vec()
}

#[test]
fn loopfm_is_dc_free_at_level() {
    // RMS R up to LEAN, then the peak held at PEAK (ADR 0166)
    // −0.9 is the cap at 100 samples a period
    for b0 in [0.0f32, -0.3, -LEAN, -0.8, -0.9] {
        let y = one_osc(b0);
        let mean = y.iter().map(|&v| f64::from(v)).sum::<f64>() / y.len() as f64;
        let r = rms(&y) / R_RMS;
        let pk = y.iter().fold(0.0f32, |m, &v| m.max(v.abs()));
        println!(
            "b0 {b0}: mean {mean:+.2e}, RMS {r:.4} R, peak {:.3} PEAK",
            pk / PEAK
        );
        assert!(mean.abs() <= 1e-4, "b0 {b0}: {mean}");
        if -b0 <= LEAN {
            assert!((r - 1.0).abs() <= 0.01, "b0 {b0}: {r}");
        } else {
            assert!(
                r < 1.0 && (pk / PEAK - 1.0).abs() <= 0.01,
                "b0 {b0}: {r} {pk}"
            );
        }
    }
    // the two halves meet at LEAN
    let (lo, hi) = (scale_of(-LEAN + 1e-4), scale_of(-LEAN - 1e-4));
    assert!((lo / hi - 1.0).abs() <= 1e-3, "{lo} {hi}");
}

/// The cap keeps the first alias at −45 dB at the deepest loop, C5–G8.
#[test]
fn loopfm_alias_gate() {
    for note in [72u8, 79, 84, 91, 96, 103] {
        for wave in [TWO_THIRDS, 1.0] {
            let fc = hz_of(note);
            let y = held(note, loopfm(1.0, wave), GATE_BLOCKS);
            let db = alias_db_lattice(&y, SR as f32, fc, fc);
            let cap = b0_cap(fc / SR as f32);
            println!("LOOPFM note {note} WAVE {wave:.2}: alias {db:.1} dB, |b0| cap {cap:.3}");
            assert!(db <= -45.0, "note {note} WAVE {wave}: {db}");
        }
    }
}

#[test]
fn loopfm_blend_zero_is_osc1_sine() {
    // OSC 2 detuned: BLEND 0 plays OSC 1 alone, a sine at R
    let p = VaParams {
        fine: [0.0, 40.0],
        coarse: [0, 7],
        ..loopfm(0.0, TWO_THIRDS)
    };
    let y = held(C4, p, 2 * SR as usize / B);
    let (re, im) = common::spectrum::fundamental(&y, SR as f32, hz_of(C4));
    let amp = f64::from(re).hypot(f64::from(im));
    let r = rms(&y) / R_RMS;
    println!("BLEND 0: fundamental {amp:.4}, RMS {r:.4} R");
    assert!((r - 1.0).abs() <= 0.01, "{r}");
    // all of its energy is the fundamental
    assert!((amp / (R_RMS * 2f64.sqrt()) - 1.0).abs() <= 0.01, "{amp}");
}

/// B's curve (ADR 0166): the −45 dB harmonic `100^e + 1`, `e =
/// 1.5·WAVE·BLEND`, so `|b0|` climbs evenly to 0.95.
#[test]
fn loopfm_curve_is_even() {
    let at = |x: f32, w: f32| -target_b0(x, w);
    assert_eq!(at(0.0, TWO_THIRDS), 0.0);
    assert_eq!(at(1.0, 0.0), 0.0);
    // BLEND 32, 64, 96, 127 at WAVE 2/3
    for (blend, want) in [(32, 0.197), (64, 0.601), (96, 0.853), (127, 0.9495)] {
        let got = at(blend as f32 / 127.0, TWO_THIRDS);
        println!("BLEND {blend}: |b0| {got:.4}");
        assert!((got - want).abs() <= 2e-3, "BLEND {blend}: {got}");
    }
    // the −45 dB harmonic at the top is the 101st
    assert!((at(1.0, TWO_THIRDS).powi(100) - 0.0056).abs() <= 1e-4);
    // WAVE 1 gets there at BLEND 2/3 and holds; the sign is the paper's
    assert!((at(TWO_THIRDS, 1.0) - at(1.0, TWO_THIRDS)).abs() <= 1e-6);
    assert_eq!(at(0.9, 1.0), at(1.0, 1.0));
    let mut last = 0.0;
    for i in 1..=127 {
        let b = at(i as f32 / 127.0, TWO_THIRDS);
        assert!(
            b > last && target_b0(i as f32 / 127.0, TWO_THIRDS) < 0.0,
            "{i}"
        );
        last = b;
    }
    // the cap shrinks with pitch and binds from about C4 at the top
    assert_eq!(b0_cap(0.5), 0.0);
    assert!(b0_cap(0.45) < 1e-3);
    assert!(b0_cap(0.01) > b0_cap(0.04));
    assert!(b0_cap(hz_of(48) / SR as f32) > at(1.0, TWO_THIRDS));
    assert!(b0_cap(hz_of(C4) / SR as f32) < at(1.0, TWO_THIRDS));
}

/// INIT's VA, held, through the engine: LOOPFM's peak stays within ~6 dB
/// of MIX's saws (the filter LEVEL clipper's knee) at every BLEND, C2–C5,
/// and its RMS within −10..+2.5 dB.
#[test]
fn loopfm_peak_stays_near_mix() {
    let init = VaParams {
        fine: [0.0, 6.0],
        stability: 0.7,
        ..VaParams::default()
    };
    let peak = |y: &[f32]| y[4 * B..].iter().fold(0.0f32, |m, &v| m.max(v.abs()));
    let blocks = SR as usize / B;
    for note in [36u8, 48, 60, 72] {
        let mix = held(
            note,
            VaParams {
                mode: VaMode::Mix,
                ..init
            },
            blocks,
        );
        let (mp, mr) = (peak(&mix), rms(&mix));
        for blend in [32u8, 64, 80, 96, 112, 127] {
            let p = VaParams {
                mode: VaMode::LoopFm,
                amount: f32::from(blend) / 127.0,
                ..init
            };
            let y = held(note, p, blocks);
            let pk = 20.0 * f64::from(peak(&y) / mp).log10();
            let lv = 20.0 * (rms(&y) / mr).log10();
            println!("note {note} BLEND {blend}: peak {pk:+.1} dB, RMS {lv:+.1} dB re MIX");
            assert!(pk <= 6.5, "note {note} BLEND {blend}: peak {pk}");
            assert!(
                (-10.0..=2.5).contains(&lv),
                "note {note} BLEND {blend}: {lv}"
            );
        }
    }
}

/// BLEND swept under a held note, a quarter of the knob at a time and the
/// whole knob in one block, never clicks.
#[test]
fn loopfm_blend_sweeps_do_not_click() {
    let base = VaParams {
        fine: [0.0, 6.0],
        ..loopfm(0.0, TWO_THIRDS)
    };
    for note in [36u8, A4] {
        let mut spans: Vec<(f32, f32, usize)> = (0..4)
            .map(|q| (q as f32 / 4.0, (q + 1) as f32 / 4.0, AT))
            .collect();
        spans.extend([(0.0, 1.0, 1), (1.0, 0.0, 1)]);
        for (lo, hi, len) in spans {
            let y = take_with(
                |_| {},
                note,
                VaParams { amount: lo, ..base },
                2 * AT + len,
                |b, p| {
                    let t = (b.saturating_sub(AT) as f32 / len as f32).min(1.0);
                    p.amount = lo + (hi - lo) * t;
                },
            );
            let held: Vec<_> = [lo, hi]
                .iter()
                .map(|&x| held(note, VaParams { amount: x, ..base }, 2 * AT + len))
                .collect();
            let (d, lim) = click(&y, &held);
            println!("note {note} BLEND {lo} → {hi} in {len}: Δ² {d:.3e} / limit {lim:.3e}");
            assert!(d <= lim, "note {note} {lo} → {hi}: {d} > {lim}");
        }
    }
}

/// BLEND 0 of two sines plays OSC 1 at MIX's level.
#[test]
fn loopfm_level_matches_mix() {
    let blocks = 2 * SR as usize / B;
    let sines = VaParams {
        coarse: [0, 7],
        fine: [0.0, 6.0],
        ..sine()
    };
    let mix = rms(&held(
        C4,
        VaParams {
            mode: VaMode::Mix,
            amount: 0.0,
            ..sines
        },
        blocks,
    ));
    let y = held(
        C4,
        VaParams {
            mode: VaMode::LoopFm,
            amount: 0.0,
            wave: [TWO_THIRDS; 2],
            ..sines
        },
        blocks,
    );
    let db = 20.0 * (rms(&y) / mix).log10();
    println!("LOOPFM BLEND 0 vs MIX: {db:+.2} dB");
    assert!(db.abs() <= 1.5, "{db}");
}

#[test]
fn loopfm_credits_its_paper() {
    use chimera_core::dsp::provenance::Provenance;
    let cites: Vec<_> = chimera_core::dsp::va::lbfm::PROVENANCE
        .iter()
        .filter_map(|p| match p {
            Provenance::Textbook { cite } => Some(*cite),
            _ => None,
        })
        .collect();
    assert!(
        cites
            .iter()
            .any(|c| c.contains("Smyth") && c.contains("CC-BY 4.0"))
    );
}
