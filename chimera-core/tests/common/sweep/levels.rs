// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// One held sound's level on each pair, after the output stage.
#[derive(Clone, Copy, Debug)]
pub struct Level {
    pub peak: [f32; DAC_PAIRS],
    pub rms: [f32; DAC_PAIRS],
    /// P1's ungated K-weighted loudness (`lufs`).
    pub lufs: f32,
    /// Part 1's bus (its voices summed, before pan, level and the trim).
    pub bus_rms: f32,
    pub bus_peak: f32,
    /// The limiter's deepest gain reduction, dB, over the trim (0 unlimited).
    pub gr_db: f32,
    /// The loudness it took from P1 over the hold, dB.
    pub limited_db: f32,
}

/// `notes` at `vel` on `patch`, held `blocks`, measured over the hold
/// (from the block the limiter's lookahead first lets through).
pub fn level(patch: Patch, notes: &[u8], vel: u8, blocks: usize) -> Level {
    let mut b = Bench::new(patch, PartParams::default(), FxParams::OFF);
    let mut tape = Tape::default();
    for blk in 0..=blocks {
        if blk == 0 {
            for &n in notes {
                b.note(MidiNote::new(n).unwrap(), Some(Velocity::new(vel).unwrap()));
            }
        }
        b.render(&mut tape);
    }
    let bus = &tape.bus[..blocks * BLOCK_SIZE];
    Level {
        peak: core::array::from_fn(|k| {
            tape.pair(k, 1, blocks + 1)
                .iter()
                .fold(0.0f32, |m, x| m.max(x.abs()))
        }),
        rms: core::array::from_fn(|k| tape.rms(k, 1, blocks + 1)),
        lufs: lufs(tape.pair(0, 1, blocks + 1)),
        bus_rms: super::rms(bus),
        bus_peak: bus.iter().fold(0.0f32, |m, x| m.max(x.abs())),
        gr_db: db(tape.pre_peak.iter().fold(0.0f32, |m, &x| m.max(x)) * OUTPUT_GAIN / CEILING)
            .max(0.0),
        limited_db: lufs(&tape.pre[..2 * BLOCK_SIZE * blocks]) + db(OUTPUT_GAIN)
            - lufs(tape.pair(0, 1, blocks + 1)),
    }
}

/// `x`'s Welch power spectrum: `n`-point Hann frames (`n` a power of two)
/// at 50 % overlap, averaged; bin `k` is `k · SR / n` Hz.
pub fn power(x: &[f32], n: usize) -> Vec<f64> {
    use std::f64::consts::TAU;
    let mut acc = vec![0.0; n / 2];
    let mut frames = 0;
    let mut i = 0;
    while i + n <= x.len() {
        let mut re: Vec<f64> = (0..n)
            .map(|k| x[i + k] as f64 * (0.5 - 0.5 * (TAU * k as f64 / n as f64).cos()))
            .collect();
        let mut im = vec![0.0; n];
        // Radix-2, in place.
        let mut j = 0;
        for a in 1..n {
            let mut bit = n >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j |= bit;
            if a < j {
                re.swap(a, j);
                im.swap(a, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let (wr, wi) = ((-TAU / len as f64).cos(), (-TAU / len as f64).sin());
            for s in (0..n).step_by(len) {
                let (mut cr, mut ci) = (1.0, 0.0);
                for k in 0..len / 2 {
                    let (a, b) = (s + k, s + k + len / 2);
                    let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                    (re[b], im[b]) = (re[a] - tr, im[a] - ti);
                    (re[a], im[a]) = (re[a] + tr, im[a] + ti);
                    (cr, ci) = (cr * wr - ci * wi, cr * wi + ci * wr);
                }
            }
            len <<= 1;
        }
        for (k, a) in acc.iter_mut().enumerate() {
            *a += re[k] * re[k] + im[k] * im[k];
        }
        frames += 1;
        i += n / 2;
    }
    acc.iter().map(|a| a / frames.max(1) as f64).collect()
}

/// `notes` at `vel` on `patch`, held `blocks`: P1's left side, limited.
pub fn p1_left(patch: Patch, notes: &[u8], vel: u8, blocks: usize) -> Vec<f32> {
    let mut b = Bench::new(patch, PartParams::default(), FxParams::OFF);
    let mut tape = Tape::default();
    for &n in notes {
        b.note(MidiNote::new(n).unwrap(), Some(Velocity::new(vel).unwrap()));
    }
    for _ in 0..blocks {
        b.render(&mut tape);
    }
    tape.out[0].iter().step_by(2).copied().collect()
}
