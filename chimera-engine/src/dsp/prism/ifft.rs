// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A 256-point inverse FFT, iterative radix-2 decimation in time, after
//! J. W. Cooley and J. W. Tukey, "An algorithm for the machine calculation
//! of complex Fourier series" (1965). Unnormalised: `x[n] = Σ X[k] e^{+i2πkn/N}`.

use crate::dsp::algo::kernel::sine;

pub const LEN: usize = 256;
const BITS: u32 = 8;

/// `e^{+i2π·turn/LEN}` from ALGO's sine table: every twiddle sits exactly
/// on a table point, so it is as exact as the table.
#[inline(always)]
fn twiddle(turn: usize) -> (f32, f32) {
    let phase = (turn as u32) << 24;
    (sine(phase.wrapping_add(1 << 30)), sine(phase))
}

/// Transforms `re` + i·`im` in place.
pub fn inverse(re: &mut [f32; LEN], im: &mut [f32; LEN]) {
    for idx in 0..LEN {
        let swapped = (idx as u32).reverse_bits() >> (32 - BITS);
        let swapped = swapped as usize;
        if swapped > idx {
            re.swap(idx, swapped);
            im.swap(idx, swapped);
        }
    }
    let mut size = 2;
    while size <= LEN {
        let half = size / 2;
        let stride = LEN / size;
        for start in (0..LEN).step_by(size) {
            for offset in 0..half {
                let (w_re, w_im) = twiddle(offset * stride);
                let (top, bottom) = (start + offset, start + offset + half);
                let t_re = w_re * re[bottom] - w_im * im[bottom];
                let t_im = w_re * im[bottom] + w_im * re[bottom];
                re[bottom] = re[top] - t_re;
                im[bottom] = im[top] - t_im;
                re[top] += t_re;
                im[top] += t_im;
            }
        }
        size *= 2;
    }
}
