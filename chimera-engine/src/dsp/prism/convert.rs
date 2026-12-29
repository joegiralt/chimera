// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM's only casts: every float/integer conversion goes through here.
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
    clampf(x, 0.0, BELOW_TWO_POW_32) as u32
}

/// `trunc_u32` as an index.
#[inline(always)]
pub fn trunc_usize(x: f32) -> usize {
    usize::try_from(trunc_u32(x)).unwrap_or(usize::MAX)
}

/// `x` truncated toward zero, held to `i16`'s range (NaN is 0).
pub fn trunc_i16(x: f32) -> i16 {
    x as i16
}
