// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::xorshift_noise;

/// A pluck at `beta` of the string, on one period of the line: `(x[i] +
/// x[i + n]) / 2` round it for `n = β·len / 2`, so harmonic k is
/// `|cos πkβ/2|` of the noise's. Its nulls are a pluck's at the odd
/// multiples of 1/β: none at the end (β 0 passes the noise whole), and at
/// the middle the 2nd, 6th, 10th…; the fundamental never. In place: each
/// cycle of `i → i + n` walked in order, its first sample kept for its
/// last.
pub(super) fn comb(line: &mut [f32], beta: f32) {
    let len = line.len();
    let n = comb_offset(beta, len);
    if n == 0 {
        return;
    }
    let (mut a, mut b) = (len, n);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    for start in 0..a {
        let first = line[start];
        let mut i = start;
        loop {
            let j = if i + n >= len { i + n - len } else { i + n };
            let next = if j == start { first } else { line[j] };
            line[i] = (line[i] + next) * 0.5;
            if j == start {
                break;
            }
            i = j;
        }
    }
}

/// `excite`'s noise, then `shape`'s comb and passes, as a stream: `(x[i]
/// + x[(i + n) % len]) / 2` from two generators, the second restarted at
/// the wrap, then each pass's one-pole `y[i] = (x[i] + y[i − 1]) / 2`.
#[derive(Clone)]
pub(super) struct Pluck {
    start: u32,
    a: u32,
    b: u32,
    i: usize,
    n: usize,
    len: usize,
    passes: usize,
    y: [f32; 7],
}

impl Pluck {
    pub(super) fn new(state: u32, len: usize, beta: f32, passes: usize) -> Self {
        let n = comb_offset(beta, len);
        let mut b = state;
        for _ in 0..n {
            xorshift_noise(&mut b);
        }
        Self {
            start: state,
            a: state,
            b,
            i: 0,
            n,
            len,
            passes: passes.min(7),
            y: [0.0; 7],
        }
    }

    /// The noise state after the pluck, as `excite` leaves it.
    pub(super) fn noise_state(&self) -> u32 {
        self.a
    }
}

impl Iterator for Pluck {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.i == self.len {
            return None;
        }
        let mut x = xorshift_noise(&mut self.a);
        if self.n > 0 {
            if self.i + self.n == self.len {
                self.b = self.start;
            }
            x = (x + xorshift_noise(&mut self.b)) * 0.5;
        }
        for y in &mut self.y[..self.passes] {
            x = if self.i == 0 { x } else { (x + *y) * 0.5 };
            *y = x;
        }
        self.i += 1;
        Some(x)
    }
}

/// `comb`'s offset at `beta` on a line of `len`: 0 for none.
fn comb_offset(beta: f32, len: usize) -> usize {
    let n = (beta * 0.5 * len as f32 + 0.5) as usize;
    if n >= len { 0 } else { n }
}
