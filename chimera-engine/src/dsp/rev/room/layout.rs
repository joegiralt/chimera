// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::halfband::HALF;
use crate::dsp::ring::RING_LEN;

use super::Heads;
use super::tables::{
    AP, DELAY, DELAY_MS, DIFFUSER, K_MIN, PER_MS, PRE, SMEAR_CAP, SMEARED, TAP_MS,
};

/// Slots each line keeps past its length and 2: one block. A line's write
/// lands on the slot the line above it read `len + 2 + GUARD − d` samples
/// earlier; run stage by stage over a segment (`block`), a writer may run
/// before that reader, so the gap must outlast a segment.
pub const GUARD: usize = HALF;

pub(super) const HEADS: Heads = {
    let mut o = PRE + 2 + GUARD;
    let pre = o - 1;
    let (mut delay, mut ap) = ([[0; 2]; 4], [[0; 2]; 4]);
    let mut l = 0;
    while l < 4 {
        let mut s = 0;
        while s < 2 {
            o += DELAY[l][s] + 2 + GUARD;
            delay[l][s] = o - 1;
            s += 1;
        }
        l += 1;
    }
    let slots = o + o % 2;
    let (mut diffuser, mut f) = ([0; 5], 0);
    let mut j = 0;
    while j < 5 {
        f += DIFFUSER[j] + 2 + GUARD;
        diffuser[j] = f - 1;
        j += 1;
    }
    l = 0;
    while l < 4 {
        let mut s = 0;
        while s < 2 {
            f += AP[l][s] + 2 + GUARD;
            ap[l][s] = f - 1;
            s += 1;
        }
        l += 1;
    }
    Heads {
        pre,
        delay,
        slots,
        diffuser,
        ap,
        fslots: f,
    }
};

/// The i16 slots, and the f32s above them.
pub const SLOTS: usize = HEADS.slots;
pub const FSLOTS: usize = HEADS.fslots;

/// The i16 accesses from the head: the writes (PRE, the eight delays),
/// PRE's new and old reads, the delays' new and old reads, the taps' new
/// and old reads (side-major).
pub(super) const W_PRE: usize = 0;
pub(super) const W_D: usize = 1;
pub(super) const R_PRE: usize = 9;
pub(super) const R_D_TO: usize = 11;
pub(super) const R_D_FROM: usize = 19;
pub(super) const R_TAP_TO: usize = 27;
pub(super) const R_TAP_FROM: usize = 43;
pub(super) const ACCESS: usize = 59;
/// The f32 accesses: the diffuser's writes and reads, the stage
/// allpasses' writes and fixed reads.
pub(super) const W_DIF: usize = 0;
pub(super) const R_DIF: usize = 5;
pub(super) const W_AP: usize = 10;
pub(super) const R_AP: usize = 18;
pub(super) const F_ACCESS: usize = 26;

/// The writes' offsets from the head (each read's own entry unused).
pub(super) const OFFSETS: [usize; ACCESS] = {
    let mut o = [0; ACCESS];
    o[W_PRE] = HEADS.pre;
    let mut j = 0;
    while j < 8 {
        o[W_D + j] = HEADS.delay[j / 2][j % 2];
        j += 1;
    }
    o
};
/// The f32 writes' offsets (each read's own entry unused).
pub(super) const F_OFFSETS: [usize; F_ACCESS] = {
    let mut o = [0; F_ACCESS];
    let mut j = 0;
    while j < 5 {
        o[W_DIF + j] = HEADS.diffuser[j];
        j += 1;
    }
    j = 0;
    while j < 8 {
        o[W_AP + j] = HEADS.ap[j / 2][j % 2];
        j += 1;
    }
    o
};
/// The longest stage allpass, ring samples.
pub(super) const AP_MAX: f32 = {
    let (mut m, mut j) = (0, 0);
    while j < 8 {
        if AP[j / 2][j % 2] > m {
            m = AP[j / 2][j % 2];
        }
        j += 1;
    }
    m as f32
};

pub(super) const FITS: () = assert!(
    SLOTS + 2 * FSLOTS <= RING_LEN
        && SLOTS < u16::MAX as usize
        && FSLOTS < u16::MAX as usize
        // Every tap inside its line at SIZE 1 (so at every k), 2 or more
        // behind its write.
        && {
            let (mut ok, mut j) = (true, 0);
            while j < 16 {
                let (side, t) = (j / 8, j % 8);
                ok &= TAP_MS[side][t] <= DELAY_MS[t / 2][t % 2]
                    && TAP_MS[side][t] * K_MIN * PER_MS >= 2.0;
                j += 1;
            }
            ok
        }
        // The smeared reads, `M − 2D` at the deepest D (twice the cap of
        // the loop's longest trip), stay 2 or more behind their write:
        // `pair_in`'s contract.
        && {
            let (mut ok, mut l) = (true, 0);
            while l < 4 {
                let trip = DELAY[l][0] + DELAY[l][1] + AP[l][0] + AP[l][1];
                ok &= AP[l][SMEARED[l]] as f32 - 2.0 * SMEAR_CAP * trip as f32 >= 2.0;
                l += 1;
            }
            ok
        }
);
