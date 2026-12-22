// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A 256-point inverse FFT, iterative radix-2 decimation in time, after
//! J. W. Cooley and J. W. Tukey, "An algorithm for the machine calculation
//! of complex Fourier series" (1965). Unnormalised: `x[n] = Σ X[k] e^{+i2πkn/N}`.

use crate::dsp::algo::kernel::sine;

pub const LEN: usize = 256;
const LEN_U16: u16 = 256;
const BITS: u32 = 8;

/// `e^{+i2π·turn/LEN}` from ALGO's sine table: every twiddle sits exactly
/// on a table point, so it is as exact as the table.
#[inline(always)]
fn twiddle(turn: u16) -> (f32, f32) {
    let phase = u32::from(turn) << 24_u32;
    (sine(phase.wrapping_add(1 << 30_u32)), sine(phase))
}

/// Transforms `re` + i·`im` in place.
pub fn inverse(re: &mut [f32; LEN], im: &mut [f32; LEN]) {
    for idx in 0..LEN_U16 {
        let swapped = idx.reverse_bits() >> (u16::BITS - BITS);
        if swapped > idx {
            re.swap(usize::from(idx), usize::from(swapped));
            im.swap(usize::from(idx), usize::from(swapped));
        }
    }
    let mut size = 2;
    while size <= LEN_U16 {
        let (half, stride) = (size / 2, LEN_U16 / size);
        let blocks = re
            .chunks_exact_mut(usize::from(size))
            .zip(im.chunks_exact_mut(usize::from(size)));
        for (re_block, im_block) in blocks {
            let (re_tops, re_bottoms) = re_block.split_at_mut(usize::from(half));
            let (im_tops, im_bottoms) = im_block.split_at_mut(usize::from(half));
            let pairs = re_tops
                .iter_mut()
                .zip(re_bottoms)
                .zip(im_tops.iter_mut().zip(im_bottoms))
                .zip(0..half);
            for (((re_top, re_bottom), (im_top, im_bottom)), offset) in pairs {
                let (w_re, w_im) = twiddle(offset * stride);
                let t_re = w_re * *re_bottom - w_im * *im_bottom;
                let t_im = w_re * *im_bottom + w_im * *re_bottom;
                *re_bottom = *re_top - t_re;
                *im_bottom = *im_top - t_im;
                *re_top += t_re;
                *im_top += t_im;
            }
        }
        size *= 2;
    }
}
