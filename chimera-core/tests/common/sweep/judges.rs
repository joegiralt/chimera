// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// What one run left: each pair's output (interleaved L, R, after the
/// limiter), Part 1's bus, and the allocator's bill each block.
#[derive(Default)]
pub struct Tape {
    pub out: [Vec<f32>; DAC_PAIRS],
    pub pre_peak: [f32; DAC_PAIRS],
    /// P1 before the limiter, a block ahead of `out`.
    pub pre: Vec<f32>,
    pub bus: Vec<f32>,
    pub bill: Vec<u32>,
    pub busy: Vec<u8>,
    pub budget: u32,
    pub refused: u32,
    pub voice_cost: u32,
}

impl Tape {
    pub fn blocks(&self) -> usize {
        self.bus.len() / BLOCK_SIZE
    }

    /// Pair `k`'s samples of blocks `a..b`, both sides.
    pub fn pair(&self, k: usize, a: usize, b: usize) -> &[f32] {
        let n = self.out[k].len();
        &self.out[k][(2 * BLOCK_SIZE * a).min(n)..(2 * BLOCK_SIZE * b).min(n)]
    }

    pub fn rms(&self, k: usize, a: usize, b: usize) -> f32 {
        super::rms(self.pair(k, a, b)).max(0.0)
    }

    pub fn peak(&self, k: usize) -> f32 {
        self.out[k].iter().fold(0.0, |m, x| m.max(x.abs()))
    }

    pub fn finite(&self) -> bool {
        self.out.iter().all(|p| p.iter().all(|x| x.is_finite()))
            && self.bus.iter().all(|x| x.is_finite())
    }

    /// The DC over blocks `a..b` of pair `k`, the larger side's: an offset
    /// both halves of the window share (the lesser of their means, if of
    /// one sign). Sub-audio movement, an FM sideband near 0 Hz or a bow's
    /// drift, averages to opposite signs and reads as none.
    pub fn dc(&self, k: usize, a: usize, b: usize) -> f32 {
        let m = (a + b) / 2;
        let mean = |a: usize, b: usize, o: usize| {
            let p = self.pair(k, a, b);
            let n = (p.len() / 2).max(1) as f64;
            (p.iter().skip(o).step_by(2).map(|&x| x as f64).sum::<f64>() / n) as f32
        };
        (0..2)
            .map(|o| {
                let (x, y) = (mean(a, m, o), mean(m, b, o));
                if x * y > 0.0 {
                    x.abs().min(y.abs())
                } else {
                    0.0
                }
            })
            .fold(0.0, f32::max)
    }

    /// The largest second difference over blocks `a..b` of pair `k`, per side.
    pub fn d2(&self, k: usize, a: usize, b: usize) -> f32 {
        let p = self.pair(k, a.saturating_sub(1), b);
        let side = |o: usize| {
            let s: Vec<f32> = p.iter().skip(o).step_by(2).copied().collect();
            s.windows(3)
                .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
                .fold(0.0f32, f32::max)
        };
        side(0).max(side(1))
    }

    /// Transient at event block `e` (heard a block later, the limiter's
    /// lookahead) against the steady states before and after it.
    /// Each steady window stops short of the events either side
    /// (`prev`, `next`), so one event's transient never hides another's.
    pub fn click(
        &self,
        k: usize,
        e: usize,
        (prev, next): (usize, usize),
        after: bool,
    ) -> Option<f32> {
        let span = |w: Range<usize>| {
            if w.is_empty() {
                0.0
            } else {
                self.d2(k, w.start, w.end)
            }
        };
        let (pre, post) = steady_windows(e, (prev, next), after);
        let t = transient_window(e);
        let trans = self.d2(k, t.start, t.end);
        let steady = span(pre).max(span(post));
        (trans > CLICK_FLOOR && trans > CLICK_RATIO * steady).then_some(trans / steady.max(1e-9))
    }

    /// Blocks from `from` until no voice is busy; `None` if never.
    pub fn freed(&self, from: usize) -> Option<usize> {
        self.busy[from..].iter().position(|&b| b == 0)
    }
}

/// P1 of `control` less `cut`'s: what the event took away or added, alone.
pub fn gone_from(control: &Tape, cut: &Tape) -> Tape {
    let mut g = Tape::default();
    g.out[0] = control.out[0]
        .iter()
        .zip(&cut.out[0])
        .map(|(c, s)| c - s)
        .collect();
    g.bus = vec![0.0; control.bus.len()];
    g
}

/// The control-diff judge: the transient at event block `e` of a tape
/// holding only what the event changed (`gone_from`), over that
/// difference's own steady state after it. `Tape::click`'s ratio without
/// its floor, so a quiet difference is judged at its own scale.
pub fn control_diff_ratio(gone: &Tape, e: usize) -> f32 {
    let heard = transient_window(e);
    let trans = gone.d2(0, heard.start, heard.end);
    let (_, post) = steady_windows(e, (0, usize::MAX), true);
    trans / gone.d2(0, post.start, post.end)
}

/// The blocks `Tape::click` hears event `e`'s transient in: the three
/// after it (the limiter's lookahead puts it a block late).
pub fn transient_window(e: usize) -> Range<usize> {
    e + 1..e + 4
}

/// `Tape::click`'s steady windows around event block `e`, before and after
/// it: the before one starts past the previous event's transient (`prev`),
/// the after one (only when the sound goes on, `after`) stops short of the
/// next event (`next`). Either may be empty.
/// How far back `steady_windows`' before window reaches.
pub const PRE_BLOCKS: usize = 40;

pub fn steady_windows(
    e: usize,
    (prev, next): (usize, usize),
    after: bool,
) -> (Range<usize>, Range<usize>) {
    let pre = e.saturating_sub(PRE_BLOCKS).max(prev + 6)..e.saturating_sub(1);
    let post = if after {
        e + 20..(e + 60).min(next.saturating_sub(1))
    } else {
        0..0
    };
    (pre, post)
}
