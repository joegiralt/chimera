// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The real bands' response to a tone at `hz` under dips `d`, as the
/// block's own filters run them: its gain, real and imaginary.
fn measured(d: &[f32; 4], hz: f32) -> (f64, f64) {
    use chimera_engine::part_eq::dsp::smart::probe;
    // Settle, then project over a whole number of the tone's periods (at
    // least a tenth of a second): a part period biases the projection,
    // most at the low end.
    let period = FS as f64 / hz as f64;
    let span = ((0.1 * FS as f64 / period).ceil().max(4.0) * period).round() as usize;
    let settle = FS as usize / 8;
    let n = (settle + span).div_ceil(BLOCK_SIZE) * BLOCK_SIZE;
    let w = |i: usize| 2.0 * std::f64::consts::PI * hz as f64 * i as f64 / FS as f64;
    let mut x: Vec<f32> = (0..n).map(|i| w(i).sin() as f32).collect();
    probe(d, &mut x, FS);
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, v) in x.iter().enumerate().skip(n - span) {
        re += *v as f64 * w(i).sin();
        im += *v as f64 * w(i).cos();
    }
    let half = span as f64 / 2.0;
    (re / half, im / half)
}

fn measured_db(cuts: [f32; 4], hz: f32) -> f64 {
    use chimera_engine::part_eq::dsp::smart::dips;
    let (re, im) = measured(&dips(&cuts.map(CutDb::new)), hz);
    10.0 * (re * re + im * im).log10()
}

/// Prints `A[c][b] = Re B_b(f_c)` of the filters as they run, whose
/// inverse is `UNMIX`: `cargo test -p chimera-engine --test
/// smart_eq_dsp_test -- --ignored --nocapture unmix`.
#[test]
#[ignore]
fn print_the_unmix_matrix_s_source() {
    for c in Band::ALL {
        let row: Vec<String> = Band::ALL
            .iter()
            .map(|b| {
                let mut d = [0.0f32; 4];
                d[b.index()] = -0.5;
                let (re, im) = measured(&d, c.centre().get());
                format!("({:.5}, {:.5})", (re - 1.0) / -0.5, im / -0.5)
            })
            .collect();
        println!("[{}],", row.join(", "));
    }
}

#[test]
fn the_real_bands_cut_what_the_page_reads() {
    // The filters as they run (LOW and LOW MID state-variable, HIGH MID
    // and HIGH direct form), not their ideal: each band alone at 6 dB
    // reads −6 dB at its centre; all four at 6 dB is −6 dB across the
    // band, not the raw sum's −8.8 dB at 428 Hz.
    for b in Band::ALL {
        let mut cuts = [0.0; 4];
        cuts[b.index()] = 6.0;
        let at = measured_db(cuts, b.centre().get());
        assert!(
            (at + 6.0).abs() < 0.5,
            "{b:?} alone reads {at:.2} dB at its centre"
        );
    }
    for hz in [100.0, 200.0, 428.0, 800.0, 1_600.0, 3_200.0, 6_400.0] {
        let at = measured_db([6.0; 4], hz);
        assert!(
            at > -6.15 && at < -4.0,
            "all four at 6 dB: {at:.2} dB at {hz} Hz"
        );
    }
    // Unity, to the projection's own error.
    assert!(measured_db([0.0; 4], 428.0).abs() < 1e-3);
}

/// How the bands' sum sits against what was asked, over a set of cuts.
#[derive(Debug, Default)]
struct Fit {
    /// The most the sum is deeper than the deepest cut asked, dB.
    deeper: f64,
    /// The most it is over unity anywhere, dB, and where.
    over: f64,
    over_hz: f32,
    /// The most a readout (`heard`) is off the filters at its centre, dB.
    readout: f64,
    /// The most a band cut alone falls short of its asked depth, dB.
    short: f64,
}

#[test]
fn the_bands_sum_against_the_cuts_asked_on_a_fine_grid() {
    use chimera_engine::part_eq::dsp::smart::{dips, heard};
    // Each band's response as it runs, at 160 points from 20 Hz to 20 kHz
    // and at the four centres: the sum is linear in the dips, so every
    // combination of cuts follows. The cuts are AMOUNT's knots' (one and
    // two ranks), the kick's dip in LOW among them.
    let mut grid: Vec<f32> = (0..160)
        .map(|i| 20.0 * 1000f32.powf(i as f32 / 159.0))
        .collect();
    grid.extend(Band::ALL.map(|b| b.centre().get()));
    let bands: Vec<[(f64, f64); 4]> = grid
        .iter()
        .map(|&hz| {
            Band::ALL.map(|b| {
                let mut d = [0.0f32; 4];
                d[b.index()] = -0.5;
                let (re, im) = measured(&d, hz);
                ((re - 1.0) / -0.5, im / -0.5)
            })
        })
        .collect();
    let db = |d: &[f32; 4], at: usize| {
        let (mut re, mut im) = (1.0, 0.0);
        for (b, (r, i)) in bands[at].iter().enumerate() {
            re += d[b] as f64 * r;
            im += d[b] as f64 * i;
        }
        10.0 * (re * re + im * im).log10()
    };
    let fit = |low: &[f32], low_mid: &[f32], clear: &[f32]| {
        let mut f = Fit::default();
        for &a in low {
            for &b in low_mid {
                for &c in clear {
                    for &e in clear {
                        let cuts = [a, b, c, e];
                        let d = dips(&cuts.map(CutDb::new));
                        let most = cuts.iter().fold(0.0f32, |m, &c| m.max(c)) as f64;
                        for (at, &hz) in grid.iter().enumerate() {
                            let g = db(&d, at);
                            f.deeper = f.deeper.max(-g - most);
                            if g > f.over {
                                (f.over, f.over_hz) = (g, hz);
                            }
                        }
                        let read = heard(&d);
                        for band in Band::ALL {
                            let g = db(&d, 160 + band.index());
                            let r = read[band.index()].get() as f64;
                            f.readout = f.readout.max((g.min(0.0) + r).abs());
                            let alone = cuts.iter().filter(|c| **c > 0.0).count() == 1;
                            if alone && cuts[band.index()] > 0.0 {
                                f.short = f.short.max(g + cuts[band.index()] as f64);
                            }
                        }
                    }
                }
            }
        }
        f
    };
    let polite = fit(&[0.0, 4.0, 6.0], &[0.0, 4.0, 6.0], &[0.0, 4.0, 6.0]);
    let deep = fit(
        &[0.0, 8.0, 10.0, 12.0, 15.0],
        &[0.0, 8.0, 12.0],
        &[0.0, 4.0, 6.0],
    );
    let over = fit(
        &[0.0, 14.0, 18.0, 21.0, 27.0],
        &[0.0, 14.0, 21.0],
        &[0.0, 6.0, 9.0],
    );
    println!("polite {polite:?}\ndeep {deep:?}\nover {over:?}");
    // The measured bounds (ADR 0296 § 6), each with a little room.
    for (name, f, deeper, boost, readout, short) in [
        ("polite", &polite, DEEPER[0], BOOST[0], READOUT[0], SHORT[0]),
        ("deep", &deep, DEEPER[1], BOOST[1], READOUT[1], SHORT[1]),
        ("over", &over, DEEPER[2], BOOST[2], READOUT[2], SHORT[2]),
    ] {
        assert!(
            f.deeper < deeper,
            "{name}: {:.3} dB deeper than asked",
            f.deeper
        );
        assert!(
            f.over < boost,
            "{name}: {:.3} dB over unity at {} Hz",
            f.over,
            f.over_hz
        );
        assert!(
            f.readout < readout,
            "{name}: readout {:.3} dB off the filters",
            f.readout
        );
        assert!(
            f.short < short,
            "{name}: a band alone {:.3} dB short",
            f.short
        );
    }
    // Between the knots: every pair of bands, each from 0 to 21 dB by
    // 0.5 (the cuts move through every depth on their way).
    let mut pairs = Fit::default();
    let steps: Vec<f32> = (0..=42).map(|i| 0.5 * i as f32).collect();
    for x in Band::ALL {
        for y in Band::ALL {
            if x.index() >= y.index() {
                continue;
            }
            for &cx in &steps {
                for &cy in &steps {
                    let mut cuts = [0.0f32; 4];
                    (cuts[x.index()], cuts[y.index()]) = (cx, cy);
                    let d = dips(&cuts.map(CutDb::new));
                    for (at, &hz) in grid.iter().enumerate() {
                        let g = db(&d, at);
                        pairs.deeper = pairs.deeper.max(-g - cx.max(cy) as f64);
                        if g > pairs.over {
                            (pairs.over, pairs.over_hz) = (g, hz);
                        }
                    }
                }
            }
        }
    }
    println!("pairs {pairs:?}");
    assert!(pairs.deeper < PAIRS_DEEPER, "{:.3} dB deeper", pairs.deeper);
    assert!(
        pairs.over < PAIRS_BOOST,
        "{:.3} dB over at {} Hz",
        pairs.over,
        pairs.over_hz
    );
    // The lift is not only between LOW MID and HIGH MID: under LOW too.
    let mut cuts = [0.0f32; 4];
    cuts[Band::LowMid.index()] = 21.0;
    let d = dips(&cuts.map(CutDb::new));
    let under = (0..160)
        .filter(|&at| grid[at] < 60.0)
        .map(|at| db(&d, at))
        .fold(0.0, f64::max);
    println!("under 60 Hz, LOW MID at 21 dB: {under:.3} dB");
    assert!(under < PAIRS_BOOST);
    // No cut is no dip, exactly.
    assert_eq!(dips(&[CutDb::ZERO; 4]), [0.0; 4]);
}
