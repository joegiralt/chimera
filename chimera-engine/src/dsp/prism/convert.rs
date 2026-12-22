// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The number conversions PRISM's DSP makes, each equal to the `as` it
//! replaces wherever that was in range.

use crate::dsp::{BELOW_TWO_POW_32, TWO_POW_32, clampf};
use crate::hw::{BLOCK_SIZE, SAMPLE_RATE_HZ};

/// `BLOCK_SIZE` as an `f32`.
pub const BLOCK_F32: f32 = 64.0;
const _: () = assert!(BLOCK_SIZE == 64, "BLOCK_F32 is BLOCK_SIZE");

/// A phase's step (a `u32` turn) for one Hz.
pub const PHASE_PER_HZ: f32 = TWO_POW_32 / SAMPLE_RATE_HZ;

/// `x` truncated toward zero, held to `0 … 2³² − 256` (NaN is 0).
#[inline(always)]
pub fn trunc_u32(x: f32) -> u32 {
    let held = clampf(x, 0.0, BELOW_TWO_POW_32);
    // SAFETY: `held` is a number in `0 … 2³² − 256`, in `u32`'s range.
    unsafe { held.to_int_unchecked() }
}

/// `trunc_u32` as an index.
#[inline(always)]
pub fn trunc_usize(x: f32) -> usize {
    let held = clampf(x, 0.0, BELOW_TWO_POW_32);
    // SAFETY: `held` is a number in `0 … 2³² − 256`, in `usize`'s range.
    unsafe { held.to_int_unchecked() }
}

/// `x` truncated toward zero, held to `i16`'s range (NaN is 0).
pub fn trunc_i16(x: f32) -> i16 {
    let held = if x.is_nan() {
        0.0
    } else {
        clampf(x, -32_768.0, 32_767.0)
    };
    // SAFETY: `held` is a number in `i16`'s range.
    unsafe { held.to_int_unchecked() }
}

/// `x` as the nearest `f32`: two exact halves, summed once.
#[inline(always)]
pub fn f32_of(x: u32) -> f32 {
    let [b0, b1, b2, b3] = x.to_le_bytes();
    let high = f32::from(u16::from_le_bytes([b2, b3]));
    let low = f32::from(u16::from_le_bytes([b0, b1]));
    high * 65_536.0 + low
}
