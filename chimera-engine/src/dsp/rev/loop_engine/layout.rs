// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(any(test, feature = "test-support"))]
use core::ops::Range;

use crate::dsp::ring::RING_LEN;

use super::{Access, DIF_F, DIF_I, DIFF, FAccess, Heads, NF, NI, TAPS, TC, Tap};

/// A LOOP TYPE's lines at their longest, ring samples: the stage delays at
/// SIZE 1, the diffuser at SPREAD's top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens<const L: usize, const S: usize> {
    /// PRE-DLY's longest.
    pub pre: usize,
    /// The diffuser's allpasses (`DIF_F32`'s f32, the rest normalised i16).
    pub diffuser: [usize; DIFF],
    /// Each loop's stage delays, then its stage allpasses.
    pub delay: [[usize; S]; L],
    pub ap: [[usize; S]; L],
}

const fn place<const L: usize, const S: usize>(n: &Lens<L, S>) -> Heads<L, S> {
    let mut o = n.pre + 2;
    let pre = o - 1;
    let mut diffuser = [0; DIFF];
    let mut j = 0;
    while j < NI {
        o += n.diffuser[DIF_I[j]] + 2;
        diffuser[DIF_I[j]] = o - 1;
        j += 1;
    }
    let (mut delay, mut ap) = ([[0; S]; L], [[0; S]; L]);
    let mut l = 0;
    while l < L {
        let mut s = 0;
        while s < S {
            o += n.delay[l][s] + 2;
            delay[l][s] = o - 1;
            s += 1;
        }
        l += 1;
    }
    let slots = o + o % 2;
    let mut f = 0;
    j = 0;
    while j < NF {
        f += n.diffuser[DIF_F[j]] + 2;
        diffuser[DIF_F[j]] = f - 1;
        j += 1;
    }
    l = 0;
    while l < L {
        let mut s = 0;
        while s < S {
            f += n.ap[l][s] + 2;
            ap[l][s] = f - 1;
            s += 1;
        }
        l += 1;
    }
    Heads {
        pre,
        diffuser,
        delay,
        ap,
        slots,
        fslots: f,
    }
}

/// A LOOP TYPE's graph: its lines, taps, smeared allpasses and send.
pub trait Layout<const L: usize, const S: usize> {
    const LENS: Lens<L, S>;
    /// Each side's taps, by rank: the first `TAPS_FIXED` always play,
    /// DENSITY fades the rest in, in order.
    const TAPS: [[Tap; TAPS]; 2];
    /// The two smeared stage allpasses, (loop, stage).
    const SMEARED: [(usize, usize); 2];
    /// The send into each loop's first delay.
    const INJECT: [f32; L];
    /// SMEAR's cap, a share of the loop (ADR 0121).
    const SMEAR_CAP: f32;

    const HEADS: Heads<L, S> = place(&Self::LENS);
    /// The i16 lines' slots, and the f32 lines' f32s above them.
    const SLOTS: usize = Self::HEADS.slots;
    const FSLOTS: usize = Self::HEADS.fslots;
    /// The longest stage allpass, ring samples.
    const AP_MAX: f32 = {
        let (mut m, mut l) = (0, 0);
        while l < L {
            let mut s = 0;
            while s < S {
                if Self::LENS.ap[l][s] > m {
                    m = Self::LENS.ap[l][s];
                }
                s += 1;
            }
            l += 1;
        }
        m as f32
    };
    /// Loop 0's stage allpasses, and 1/its stage delays at SIZE 1: SIZE's
    /// k from its round trip.
    const AP0: f32 = {
        let (mut a, mut s) = (0, 0);
        while s < S {
            a += Self::LENS.ap[0][s];
            s += 1;
        }
        a as f32
    };
    const INV_D0: f32 = {
        let (mut d, mut s) = (0, 0);
        while s < S {
            d += Self::LENS.delay[0][s];
            s += 1;
        }
        1.0 / d as f32
    };
    /// Every i16 access's offset from the head that no length moves: the
    /// writes (`Access`). The reads are filled in each block.
    const OFFSETS: [usize; MAX_ACCESS] = fixed_offsets(&Self::HEADS);
    /// The f32 accesses (`FAccess`): the f32 diffuser allpasses' writes,
    /// the stage allpasses' writes and fixed reads; the diffuser's reads
    /// are filled in each block.
    const F_OFFSETS: [usize; MAX_F_ACCESS] = {
        let mut o = [0; MAX_F_ACCESS];
        let mut j = 0;
        while j < NF {
            o[FAccess::<L, S>::W_DF + j] = Self::HEADS.diffuser[DIF_F[j]];
            j += 1;
        }
        let mut l = 0;
        while l < L {
            let mut s = 0;
            while s < S {
                let j = l * S + s;
                o[FAccess::<L, S>::W_AP + j] = Self::HEADS.ap[l][s];
                o[FAccess::<L, S>::R_AP + j] = Self::HEADS.ap[l][s] - Self::LENS.ap[l][s];
                s += 1;
            }
            l += 1;
        }
        o
    };
    /// The i16 and f32 accesses, every one in its segment.
    const ACCESS: usize = 3 + 3 * NI + 3 * L * S + 2 * TAPS + 2 * TC;
    const F_ACCESS: usize = 3 * NF + 2 * L * S;
    /// The smeared reads, `M − 2D` at the deepest D (twice the cap of the
    /// longest loop), stay 2 or more behind their write: `pair_in`'s
    /// contract.
    const SMEAR_FITS: bool = {
        let (mut m, mut ok) = (0, true);
        while m < 2 {
            let (l, st) = Self::SMEARED[m];
            let (mut trip, mut s) = (0, 0);
            while s < S {
                trip += Self::LENS.delay[l][s] + Self::LENS.ap[l][s];
                s += 1;
            }
            let d = Self::LENS.ap[l][st] as f32 - 2.0 * Self::SMEAR_CAP * trip as f32;
            ok &= d >= 2.0 && Self::LENS.ap[l][st] < Self::FSLOTS;
            m += 1;
        }
        ok
    };
    /// Every tap reads a stage line that exists, and the taps one
    /// crossfade moves (one stage line a loop, both sides) fit `TC`.
    const TAPS_FIT: bool = {
        let mut ok = true;
        let mut j = 0;
        while j < 2 * TAPS {
            let t = Self::TAPS[j / TAPS][j % TAPS];
            ok &= t.lp < L && t.stage < S;
            j += 1;
        }
        let mut line = 0;
        while line < L * S {
            let (mut n, mut j) = (0, 0);
            while j < 2 * TAPS {
                let t = Self::TAPS[j / TAPS][j % TAPS];
                n += (t.lp * S + t.stage == line) as usize;
                j += 1;
            }
            ok &= L * n <= TC;
            line += 1;
        }
        ok
    };
    const FITS: () = assert!(
        Self::SLOTS + 2 * Self::FSLOTS <= RING_LEN
            && Self::SLOTS < u16::MAX as usize
            && Self::FSLOTS < u16::MAX as usize
            && Self::ACCESS == MAX_ACCESS
            && Self::F_ACCESS == MAX_F_ACCESS
            && Self::SMEAR_FITS
            && Self::TAPS_FIT
    );

    /// The i16 regions a level-plan test reads, from the head: PRE, then
    /// the diffuser and the stage delays. A head's own slot is the next
    /// written, so it still holds what the line above wrote a lap ago:
    /// PRE's is left out.
    #[cfg(any(test, feature = "test-support"))]
    fn regions() -> [Range<usize>; 2] {
        let h = Self::HEADS;
        [0..h.pre, h.pre + 1..h.delay[L - 1][S - 1]]
    }
}

/// HALL's i16 and f32 accesses: 4 stages in all.
pub(super) const MAX_ACCESS: usize = 45;
pub(super) const MAX_F_ACCESS: usize = 20;

/// `Layout::OFFSETS`: the writes at their heads; the rest 0.
const fn fixed_offsets<const L: usize, const S: usize>(h: &Heads<L, S>) -> [usize; MAX_ACCESS] {
    let mut o = [0; MAX_ACCESS];
    o[Access::<L, S>::W_PRE] = h.pre;
    let mut j = 0;
    while j < NI {
        o[Access::<L, S>::W_DIF + j] = h.diffuser[DIF_I[j]];
        j += 1;
    }
    let mut l = 0;
    while l < L {
        let mut s = 0;
        while s < S {
            o[Access::<L, S>::W_D + l * S + s] = h.delay[l][s];
            s += 1;
        }
        l += 1;
    }
    o
}
