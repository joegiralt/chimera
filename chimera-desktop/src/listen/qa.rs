// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::dsp::va::VaMode;
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;

/// Claude's QA of a render (QA before UAT).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Qa {
    pub peak_dbfs: f32,
    /// The worst sample's `isolation` under either detector (`qa`).
    pub click_ratio: f32,
    /// The sample it scored at.
    pub click_at: usize,
    pub non_finite: usize,
}

/// A render passes at most this `click_ratio`: tuned on the LOOP renders
/// (≤ 1.92) and the test clicks (≥ 4).
pub const CLICK_RATIO: f32 = 3.0;

/// Why `snd`'s clicks are left to the ear instead of `CLICK_RATIO`, if
/// they are. VA's RING multiplies two edged waves, and where their edges
/// meet the product pulses: two saws read 17× at a note's onset (private #488).
/// The ideal additive-saw reference pulses the same, so it is RING's
/// character, not a fault (judged 2026-10-13); its DSP is unchanged. Only
/// RING: XOR and BITS are exempt from the alias gate (ADR 0118 point 3),
/// not from this one.
pub fn click_exempt(snd: &Sound) -> Option<&'static str> {
    (snd.params.engine() == EngineType::Va && snd.params.va().mode == VaMode::Ring)
        .then_some("VA RING: the product pulses where both edges meet (#488)")
}

/// A render must be louder than this: silence is a failed render.
pub const SILENT_DBFS: f32 = -80.0;

/// Detector values at or under this are not clicks (−60 dBFS).
const FLOOR: f32 = 1e-3;

/// How far a click looks for its peers: ±64 ms, a period down to 15.6
/// Hz, C1's sub (C0, 16.4 Hz). ±1024 (47 Hz) read a low sub's edges, one a
/// period, as clicks (private #485).
const REACH: usize = 3_072;

/// Samples about a candidate that its own click spreads into.
const OWN: usize = 2;

/// Block length of `isolation`'s running maxima.
const BLOCK: usize = 64;

/// The worst ratio of a sample of `r` (over `FLOOR`) to the largest of
/// its peers within ±`REACH`, the sample's own ±`OWN` left out. A periodic
/// edge has peers as large one period away; a click has none. With the
/// sample it is at.
fn isolation(r: &[f32], skip: &[bool]) -> (f32, usize) {
    let a: Vec<f32> = r.iter().map(|v| v.abs()).collect();
    let blocks: Vec<f32> = a
        .chunks(BLOCK)
        .map(|c| c.iter().fold(0f32, |m, &v| m.max(v)))
        .collect();
    // The largest of `a[lo..hi]`: loose ends sample by sample, whole blocks
    // by their maxima.
    let max = |lo: usize, hi: usize| {
        let (mut m, mut i) = (0f32, lo);
        while i < hi {
            if i % BLOCK == 0 && i + BLOCK <= hi {
                m = m.max(blocks[i / BLOCK]);
                i += BLOCK;
            } else {
                m = m.max(a[i]);
                i += 1;
            }
        }
        m
    };
    let n = a.len();
    (0..n)
        .filter(|&i| a[i] > FLOOR && !skip[i])
        .map(|i| {
            let left = max(i.saturating_sub(REACH), i.saturating_sub(OWN));
            let right = max((i + OWN + 1).min(n), (i + REACH + 1).min(n));
            (a[i] / left.max(right).max(f32::MIN_POSITIVE), i)
        })
        .fold((0.0, 0), |m, r| if r.0 > m.0 { r } else { m })
}

/// Two detectors, each judged by `isolation`: the second difference
/// `x[i+1] − 2x[i] + x[i−1]`, which finds a small click in a smooth wave;
/// and the residual from a 5-point running median, which leaves a
/// band-limited edge (monotone) alone and finds a click riding on one.
/// A median of the second difference over a window (the first idea) failed
/// a clean saw at 60–270×: one edge in a window looks like a click.
pub fn qa(x: &[f32]) -> Qa {
    qa_takes(x, &[])
}

/// How long an onset is judged by its step, not its bend: 2 ms, the
/// engine's 1 ms note-on ramp and the attack's first cycle of a high note.
const ONSET: usize = 96;

/// An onset's steepest step may be this many times the material's own
/// after it (`REACH`), or this share of its level (twice the engine's 1 ms
/// smoothstep ramp's steepest, 1.5/48), before it is a click.
const ONSET_STEP: f32 = 3.0;
const ONSET_RAMP: f32 = 1.0 / 16.0;

/// `qa`, told where `takes` start (fresh notes, the render's first
/// included): a take's onset from silence has no peers before it, and its
/// attack (the engine's declicked ramp, then the source's own) bends more
/// than anything after it, so curvature alone flags it (private #385). The first
/// `ONSET` samples of each take are judged instead by their steepest step,
/// against the material's own over the `REACH` after or the declick ramp's
/// at the onset's level: a step at an onset still fails.
pub fn qa_takes(x: &[f32], takes: &[usize]) -> Qa {
    let finite = |s: &&f32| s.is_finite();
    let peak = x.iter().filter(finite).fold(0f32, |a, s| a.max(s.abs()));
    let y: Vec<f32> = x
        .iter()
        .map(|&s| if s.is_finite() { s } else { 0.0 })
        .collect();
    let n = y.len();
    let d2: Vec<f32> = (0..n)
        .map(|i| match (i.checked_sub(1), y.get(i + 1)) {
            (Some(p), Some(&q)) => q - 2.0 * y[i] + y[p],
            _ => 0.0,
        })
        .collect();
    let med: Vec<f32> = (0..n)
        .map(|i| {
            let (Some(lo), Some(_)) = (i.checked_sub(2), y.get(i + 2)) else {
                return 0.0;
            };
            let mut w: [f32; 5] = y[lo..lo + 5].try_into().expect("five samples");
            w.sort_unstable_by(f32::total_cmp);
            y[i] - w[2]
        })
        .collect();
    let mut skip = vec![false; n];
    let mut onset = (0f32, 0usize);
    for &t in takes.iter().filter(|&&t| t < n) {
        let end = (t + ONSET).min(n);
        skip[t..end].fill(true);
        let step = |lo: usize, hi: usize| {
            (lo.max(1)..hi.min(n))
                .map(|i| (y[i] - y[i - 1]).abs())
                .fold(0f32, f32::max)
        };
        let level = y[t..end].iter().fold(0f32, |m, v| m.max(v.abs()));
        let bar = (ONSET_STEP * step(end, end + REACH))
            .max(ONSET_RAMP * level)
            .max(FLOOR);
        // On `CLICK_RATIO`'s scale: the bar passes at it.
        let r = step(t, end) / bar * CLICK_RATIO;
        if r > onset.0 {
            onset = (r, t);
        }
    }
    let (a, b) = (isolation(&d2, &skip), isolation(&med, &skip));
    let (click_ratio, click_at) = [a, b, onset]
        .into_iter()
        .fold((0f32, 0), |m, r| if r.0 > m.0 { r } else { m });
    Qa {
        peak_dbfs: 20.0 * peak.log10(),
        click_ratio,
        click_at,
        non_finite: n - x.iter().filter(finite).count(),
    }
}

impl Qa {
    /// Finite, sounding, at or under 0 dBFS, and click-free.
    pub fn passes(&self) -> bool {
        self.sounds() && self.click_ratio <= CLICK_RATIO
    }

    /// Finite, sounding and at or under 0 dBFS: all but the click bar.
    pub fn sounds(&self) -> bool {
        self.non_finite == 0 && self.peak_dbfs > SILENT_DBFS && self.peak_dbfs <= 0.0
    }
}
