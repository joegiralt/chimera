// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Kind, Lin, Pair, Ramps, Run, SAW_ANCHOR, Shaped, TRI_ANCHOR, Wave, Way, Weight};
use crate::dsp::{Unit, clampf};

/// Where the sub flips at SHAPE constants `sh`: the saw's main edge,
/// `1 − s²/8` (private #485). At SHAPE 0 it is the wrap, 1 exactly; above it the
/// edge comes before the wrap, and a sub flipped at the wrap left a notch
/// between the two steps every cycle.
#[inline(always)]
pub(super) fn flip_place(sh: &Shaped) -> f32 {
    1.0 + sh.saw_e1
}

impl Ramps {
    /// WAVE `j` samples in (`val`), held to 0..1.
    #[inline(always)]
    pub(super) fn wave_at(&self, j: usize) -> Unit {
        Unit::new(val(self.wave, j))
    }
}

/// A ramp's value `j` samples in: sample `i` is `j = i + 1`, 0 the one
/// before the block.
#[inline(always)]
pub(super) fn val((from, step): (f32, f32), j: usize) -> f32 {
    from + step * j as f32
}

/// The pair sample `i` plays on `r`.
#[inline(always)]
pub(super) fn seg(r: &Ramps, i: usize) -> Pair {
    Pair::at(r.wave_at(i + 1))
}

/// How far a block's WAVE ramp may go from `from` toward `to`: across one
/// segment edge at most (ADR 0118). Past a second edge it
/// stops just short of it, and the rest is the next block's: WAVE never
/// snaps, a jump end to end lands in two blocks, and an oscillator crosses
/// one edge a block at most.
pub fn wave_reach(from: f32, to: f32) -> f32 {
    match (Pair::at(Unit::new(from)), Pair::at(Unit::new(to))) {
        // up from the first segment: short of the saw (inside the second)
        (Pair::SineTri, Pair::SawPulse) => to.min(SAW_ANCHOR.get() - 1e-6),
        // down from the third: short of the triangle (inside the second)
        (Pair::SawPulse, Pair::SineTri) => to.max(TRI_ANCHOR.get() + 1e-6),
        // within a segment or into the next: as asked
        _ => to,
    }
}

/// The end of the run on `pair` from `i0` in an `n`-sample block that
/// leaves it: the first sample past the segment's edge. WAVE's ramp is
/// linear, so the crossing is solved for, and the solve is the split: a
/// sample that rounding leaves on either side plays its pair within a hair
/// of the edge, where both pairs are the anchor's pure wave. At least one
/// sample, at most the block.
#[inline(never)]
pub(super) fn run_end(r: &Ramps, pair: Pair, i0: usize, n: usize) -> usize {
    let (from, step) = r.wave;
    // the segment's edge WAVE leaves by: its second wave's anchor going up
    let (lo, hi) = pair.waves();
    let edge = match Way::of(step) {
        Way::Up => hi.anchor(),
        Way::Down => lo.anchor(),
    };
    // sample i plays j = i + 1: the first j past the edge (`as` saturates,
    // NaN to 0); max/min, not clamp: no assert (and no panic path) in audio
    (((edge.get() - from) / step) as usize).max(i0 + 1).min(n)
}

/// The pair `a`, `b`'s constants and places from SHAPE constants `sh`,
/// `b` weighted `f`.
#[inline(always)]
pub(super) fn at(a: Wave, b: Wave, sh: &Shaped, f: Weight) -> ([f32; 6], [f32; 4]) {
    let f = f.get();
    let (ca, cb) = (a.consts(sh, 1.0 - f), b.consts(sh, f));
    let (pa, pb) = (a.pos(sh), b.pos(sh));
    (
        [ca[0], ca[1], ca[2], cb[0], cb[1], cb[2]],
        [pa[0], pa[1], pb[0], pb[1]],
    )
}

/// `at` between the block's SHAPE ends, `x` of the way: a run's end or
/// start at a WAVE segment crossing. The constants themselves are lerped
/// (each linear in its weight), so a value stays between its ends' and the
/// block's peak bound holds. Inlined: its arrays stay in registers (the
/// count then bills it on every run's way, crossing or not).
#[inline(always)]
pub(super) fn at_lerp<A: Kind, B: Kind>(
    (sh0, sh1): (&Shaped, &Shaped),
    x: f32,
    f: Weight,
) -> ([f32; 6], [f32; 4]) {
    let (c0, p0) = at(A::WAVE, B::WAVE, sh0, f);
    let (c1, p1) = at(A::WAVE, B::WAVE, sh1, f);
    let l = |a: f32, b: f32| a + (b - a) * x;
    (
        core::array::from_fn(|k| l(c0[k], c1[k])),
        core::array::from_fn(|k| l(p0[k], p1[k])),
    )
}

/// Every wave's SHAPE constants at the end of the block on `r`.
#[inline(never)]
pub(super) fn end_shape(r: &Ramps, n: usize) -> Shaped {
    Shaped::all(Unit::new(val(r.shape, n)).get(), val(r.inc, n))
}

/// The bound on |output| over a block whose WAVE runs `w0` → `w1` (linear)
/// while each wave's constants lerp from `sh0`'s to `sh1`'s (a wave's peak
/// lerps with them): the path is split where it passes a pure wave (an
/// anchor, which can peak above both ends); on each piece the crossfaded
/// peak is a quadratic in time, bounded by its ends plus a quarter of its
/// curvature.
pub(super) fn bound(sh0: &Shaped, sh1: &Shaped, w0: Unit, w1: Unit) -> f32 {
    let (k0, k1) = (Pair::at(w0), Pair::at(w1));
    let (w0, w1) = (w0.get(), w1.get());
    // no anchor passed (the steady case): one piece
    if k0 == k1 {
        let (p0, p1) = (sh0.peaks(), sh1.peaks());
        return match k0 {
            Pair::SineTri => piece(Pair::SineTri, &p0, &p1, (w0, w1), (0.0, 1.0)),
            Pair::TriSaw => piece(Pair::TriSaw, &p0, &p1, (w0, w1), (0.0, 1.0)),
            Pair::SawPulse => piece(Pair::SawPulse, &p0, &p1, (w0, w1), (0.0, 1.0)),
        };
    }
    bound_split(sh0, sh1, (w0, w1), (k0, k1))
}

/// `bound` across anchors: a piece for each pair the path is on (pairs
/// `k0` to `k1`), over the stretch it is on it.
#[inline(never)]
fn bound_split(sh0: &Shaped, sh1: &Shaped, (w0, w1): (f32, f32), (k0, k1): (Pair, Pair)) -> f32 {
    let rdw = 1.0 / (w1 - w0);
    // when the path is at WAVE `a`, held to the block (an anchor not
    // passed lands on an end)
    let at = |a: f32| clampf((a - w0) * rdw, 0.0, 1.0);
    let (t1, t2) = (at(TRI_ANCHOR.get()), at(SAW_ANCHOR.get()));
    let (p0, p1) = (sh0.peaks(), sh1.peaks());
    let w = (w0, w1);
    let (lo, hi) = (k0.min(k1), k0.max(k1));
    // the path rises through the pairs or falls; a pair it is not on adds 0
    let on = |k: Pair, v: f32| if lo <= k && k <= hi { v } else { 0.0 };
    let (s0, s1, s2) = if w1 > w0 {
        ((0.0, t1), (t1, t2), (t2, 1.0))
    } else {
        ((t1, 1.0), (t2, t1), (0.0, t2))
    };
    on(Pair::SineTri, piece(Pair::SineTri, &p0, &p1, w, s0))
        .max(on(Pair::TriSaw, piece(Pair::TriSaw, &p0, &p1, w, s1)))
        .max(on(Pair::SawPulse, piece(Pair::SawPulse, &p0, &p1, w, s2)))
}

/// `bound` on the piece `ta..tb` of the path, on `pair`, each wave's
/// peak lerping from `pk0`'s to `pk1`'s.
#[inline(always)]
fn piece(
    pair: Pair,
    pk0: &[f32; 4],
    pk1: &[f32; 4],
    (w0, w1): (f32, f32),
    (ta, tb): (f32, f32),
) -> f32 {
    let dw = w1 - w0;
    let (wa, wb) = (w0 + dw * ta, w0 + dw * tb);
    let pk = |i: usize, t: f32| {
        let (a, b) = (pk0[i], pk1[i]);
        a + (b - a) * t
    };
    let (a, b) = pair.waves();
    let (a, b) = (a.index(), b.index());
    // the weight held to the pair's segment: an end of the path past it
    // plays one wave
    let f = |w: f32| pair.weight(Unit::new(w)).clamped().get();
    let (fa, fb) = (f(wa), f(wb));
    let g = |t: f32, fw: f32| (1.0 - fw) * pk(a, t) + fw * pk(b, t);
    let curve = (fb - fa) * ((pk(b, tb) - pk(b, ta)) - (pk(a, tb) - pk(a, ta)));
    g(ta, fa).max(g(tb, fb)) + 0.25 * curve.abs()
}

/// WAVE's pulse end at `inc` and SHAPE `shape`, held (`tick_pulse`).
#[inline(always)]
pub(super) fn pulse_ramps(inc: f32, shape: Unit) -> Ramps {
    Ramps {
        inc: (inc, 0.0),
        wave: (1.0, 0.0),
        shape: (shape.get(), 0.0),
    }
}

/// The fraction of `x` (|x| < 2³¹), in 0..1.
#[inline(always)]
pub(super) fn frac(x: f32) -> f32 {
    x - floor(x)
}

/// ⌊x⌋ for |x| < 2³¹, exact either way: VRINTM on the M7, the integer
/// round trip on the host.
#[inline(always)]
pub(super) fn floor(x: f32) -> f32 {
    #[cfg(all(target_arch = "arm", target_feature = "vfp2"))]
    {
        let r: f32;
        // SAFETY: one register-to-register VFP op (FPv5's VRINTM); no
        // memory or stack touched. It may set FPSCR's IOC on a signalling
        // NaN; nothing reads it.
        unsafe {
            core::arch::asm!("vrintm.f32 {r}, {x}", r = lateout(sreg) r, x = in(sreg) x,
                options(pure, nomem, nostack));
        }
        r
    }
    #[cfg(not(all(target_arch = "arm", target_feature = "vfp2")))]
    {
        let i = x as i32;
        (if (i as f32) > x { i - 1 } else { i }) as f32
    }
}

impl Lin {
    /// The value `t` samples back (0..1): the crossing instant.
    #[inline(always)]
    pub(super) fn back(self, t: f32) -> f32 {
        self.v - self.d * t
    }
}

impl Run {
    pub(super) const ZERO: Self = Self {
        c: [Lin { v: 0.0, d: 0.0 }; 6],
        u: [0.0; 4],
        od: [0.0; 4],
        rcp: [0.0; 4],
        ar: [0.0; 4],
        rinc: 0.0,
        inc: 0.0,
        dinc: 0.0,
        y0: 0.0,
        d0: 0.0,
    };
}
