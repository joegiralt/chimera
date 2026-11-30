// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(any(test, feature = "test-support"))]
use super::Correction;
#[cfg(any(test, feature = "test-support"))]
use super::EDGE_LOG;
use super::ramps::{floor, frac};
use super::{Blk, Edges, JUMP, Kind, Leg, Lin, NO_WRAP, PM_JUMPS, Ramps, Turn, VarOsc, door};
use crate::dsp::clampf;
use crate::dsp::va::blep::{blamp_into, blamp6_into, blep_into};
use crate::dsp::va::stability::WrapJitter;

impl VarOsc {
    /// The run of samples `i0..i1` on the pair `A`, `B`: a plain
    /// instance (`MOD`'s are `door::run`).
    #[inline(never)]
    #[expect(
        clippy::too_many_arguments,
        reason = "the block kernel's inputs, read where they live: bundling them would only be unpacked here"
    )]
    pub(super) fn run<
        A: Kind,
        B: Kind,
        const N: usize,
        const REC: bool,
        const SYNC: bool,
        const FLIP: bool,
        const MOD: bool,
    >(
        &mut self,
        blk: &Blk,
        span: (usize, usize),
        r: &Ramps,
        out: &mut [f32; N],
        mk: &mut [[f32; 2]; N],
        jit: &mut WrapJitter,
        draw: &mut impl FnMut() -> WrapJitter,
        m: &[f32; N],
        km: (f32, f32),
    ) {
        self.run_in::<A, B, N, REC, SYNC, FLIP, MOD, false, false>(
            blk, span, r, out, mk, jit, draw, m, km,
        );
    }

    /// `run`'s body: its setup, then its per-sample loop.
    #[expect(
        clippy::too_many_lines,
        reason = "the oscillator pair's setup and per-sample loop over shared locals (hot path); splitting it is chimera#30"
    )]
    #[inline(always)]
    #[expect(
        clippy::too_many_arguments,
        reason = "the block kernel's inputs, read where they live: bundling them would only be unpacked here"
    )]
    pub(super) fn run_in<
        A: Kind,
        B: Kind,
        const N: usize,
        const REC: bool,
        const SYNC: bool,
        const FLIP: bool,
        const MOD: bool,
        const PH: bool,
        const ANCHOR: bool,
    >(
        &mut self,
        blk: &Blk,
        (i0, i1): (usize, usize),
        r: &Ramps,
        out: &mut [f32; N],
        mk: &mut [[f32; 2]; N],
        jit: &mut WrapJitter,
        draw: &mut impl FnMut() -> WrapJitter,
        m: &[f32; N],
        km: (f32, f32),
    ) {
        let run = self.setup::<A, B, SYNC, MOD>(blk, (i0, i1), r, N);
        // each edge's place at the run's end, set by `setup` (`ANCHOR`)
        let end = self.pos;
        // PHASE (ADR 0160): OSC 1 takes jumps at their marks (`MOD`), OSC 2
        // reports its steps for them
        let (jumps, steps) = (MOD && PH && !SYNC, PH && !MOD);
        let (mut p, mut held, mut h, mut j) = (self.phase, self.held, self.h, *jit);
        // the read phase, its direction and this sample's rate (`MOD`)
        let (mut rd, mut dir, mut rr) = (self.read, self.dir, 0.0f32);
        // the next event's place (`FLIP` only): the sub's flip place until
        // the phase passes it this cycle, then the wrap. The place is 1
        // exactly at SHAPE 0, so the flip is the wrap, bit for bit
        let (th, mut done) = (blk.flip, self.flipped);
        let mut g = if FLIP && !done { th } else { 1.0 };
        let (mut c, mut u, mut od, rcp, ar) = (run.c, run.u, run.od, run.rcp, run.ar);
        let (mut inc, dinc) = (run.inc, run.dinc);
        // each edge's phase since it moves with the phase and against its
        // place; a wrap moves both, so it leaves `u` alone
        let edged = |k: usize| {
            if k < 2 {
                A::EDGES.tracked()
            } else {
                B::EDGES.tracked()
            }
        };
        // B's constant term rides in A's when both have one; -0.0 in its
        // place adds nothing (`x + -0.0` is `x`)
        let merged = A::BIAS && B::BIAS;
        let bias = |l: Lin| if merged { -0.0 } else { l.v };
        for i in i0..i1.min(N) {
            if ANCHOR && !MOD {
                // each edge's place re-anchored this sample, as a lone
                // `tick`'s setup does (`glide`, a one-sample run)
                for (k, (d, &end)) in od.iter_mut().zip(&end).enumerate() {
                    if edged(k) {
                        let o = p - u[k];
                        *d = end + floor(o - end + 0.5) - o;
                    }
                }
            }
            inc += dinc;
            let ie = inc * j.factor();
            for (k, l) in c.iter_mut().enumerate() {
                if !(merged && k == 3) {
                    l.v += l.d;
                }
            }
            let ca = [c[0], c[1], c[2]];
            let cb = [c[3], c[4], c[5]];
            // -0.0: `y + acc` is `y` itself when nothing crossed
            let mut acc = -0.0f32;
            // a lone `tick` both reads a sync and writes its wrap here
            let t = if SYNC { mk[i][0] } else { NO_WRAP };
            // PHASE's OSC 2: this sample's steps, a mark for OSC 1's next
            // sample (`door::osc2_steps`)
            let mut rep = [0.0f32; 2];
            if jumps && mk[i][0] < JUMP {
                // a jump's mark, before the marks are cleared: the read
                // moved up to the jump, the jump, then set back so the
                // sample's own motion and crossings play the rest
                let x = self.pm_scale.0 + self.pm_scale.1 * (i + 1) as f32;
                // the read's rate after it, as below, and before it (FM's
                // modulator steps the rate, `km.0`; PHASE's the read)
                let step = x * mk[i][1];
                let after = ie * (dir + km.0 * m[i]) + km.1 * m[i];
                let turn = Turn {
                    ago: JUMP - 1.0 - mk[i][0],
                    jump: km.1 * step,
                    rates: [after - km.0 * ie * step, after].map(|rate| rate - floor(rate + 0.5)),
                };
                let mut st = Leg {
                    u,
                    h,
                    rd,
                    held,
                    acc,
                };
                door::jump::<A, B>(self, &mut st, turn, &od, (ca, cb));
                Leg {
                    u,
                    h,
                    rd,
                    held,
                    acc,
                } = st;
            }
            if REC && FLIP {
                mk[i] = [NO_WRAP; 2];
            } else if REC {
                mk[i][0] = NO_WRAP;
            } else if FLIP {
                mk[i][1] = NO_WRAP;
            }
            let p1 = if SYNC && !MOD && t >= 0.0 {
                // the reset `t` samples ago, in time order: own edges up to
                // it, the reset, own edges after it (below, as any sample's)
                let dp = ie * (1.0 - t);
                let pre = p + dp;
                // the flip up to the reset (the reset starts a new cycle)
                if FLIP && !done && pre >= g {
                    mk[i][1] = clampf(t + (pre - g) * run.rinc, 0.0, 1.0);
                }
                for (k, u) in u.iter_mut().enumerate() {
                    if edged(k) {
                        *u += dp - od[k];
                    }
                }
                if A::EDGES.tracked() {
                    for e in 0..2 {
                        let k = (rcp[e], ar[e]);
                        self.cross::<A, false, false>(
                            e,
                            &mut u[e],
                            t,
                            k,
                            0.0,
                            ca,
                            &mut h,
                            (&mut held, &mut acc),
                            &mut rep,
                        );
                    }
                }
                if B::EDGES.tracked() {
                    for e in 0..2 {
                        let k = (rcp[e + 2], ar[e + 2]);
                        let ue = &mut u[e + 2];
                        self.cross::<B, false, false>(
                            e,
                            ue,
                            t,
                            k,
                            0.0,
                            cb,
                            &mut h,
                            (&mut held, &mut acc),
                            &mut rep,
                        );
                    }
                }
                // y(0) − y(φ⁻) and the slopes' difference × inc
                let pw = if pre >= 1.0 { pre - 1.0 } else { pre };
                let (va, vb) = (ca.map(|l| l.v), [bias(cb[0]), cb[1].v, cb[2].v]);
                let y = A::value(va, pw, [u[0], u[1]], h) + B::value(vb, pw, [u[2], u[3]], h);
                let d = A::slope(va, pw, [u[0], u[1]]) + B::slope(vb, pw, [u[2], u[3]]);
                let (step, slope) = (run.y0 - y, (run.d0 - d) * ie);
                if self.apply(t, step, slope) {
                    blep_into(&mut held, &mut acc, t, step);
                    blamp_into(&mut held, &mut acc, t, slope);
                }
                if pre >= 1.0 {
                    if REC {
                        mk[i][0] = clampf(t + (pre - 1.0) * run.rinc, 0.0, 1.0);
                    }
                    j = draw();
                }
                // the cycle restarts at the reset
                if FLIP {
                    (done, g) = (false, th);
                }
                // each edge's phase at 0 is `u − φ⁻` mod 1 (`u` and the
                // wrapped φ⁻ are in 0..1); phase 0 itself is no edge
                let p1 = t * ie;
                let mut v = [0.0f32; 4];
                for (k, u) in u.iter_mut().enumerate() {
                    if !edged(k) {
                        continue;
                    }
                    v[k] = *u - pw;
                    if v[k] < 0.0 {
                        v[k] += 1.0;
                    }
                    *u = v[k] + p1;
                }
                // the pulse at 0: high where the phase since the rise is
                // the shorter (`high`)
                if A::FLIPS {
                    h = if v[0] < v[1] { 1.0 } else { 0.0 };
                }
                if B::FLIPS {
                    h = if v[2] < v[3] { 1.0 } else { 0.0 };
                }
                p1
            } else {
                let mut q = p + ie;
                // `g` is never past the wrap: short of it, neither event (one
                // compare on the way with none)

                if q >= g {
                    if FLIP && !done {
                        mk[i][1] = ((q - g) * run.rinc).min(1.0);
                        (done, g) = (true, 1.0);
                    }
                    if q >= 1.0 {
                        q -= 1.0;
                        if REC {
                            mk[i][0] = (q * run.rinc).min(1.0);
                        }
                        if FLIP {
                            (done, g) = (false, th);
                        }
                        j = draw();
                    }
                }
                if !MOD {
                    for (k, u) in u.iter_mut().enumerate() {
                        if edged(k) {
                            *u += ie - od[k];
                        }
                    }
                }
                q
            };
            if MOD {
                // the read's rate, wrapped to the nearest cycle: a whole
                // cycle's jump is no motion for a periodic wave
                let mi = m[i];
                let rate = |d: f32| {
                    let x = ie * (d + km.0 * mi) + km.1 * mi;
                    x - floor(x + 0.5)
                };
                rr = rate(dir);
                if SYNC && t >= 0.0 {
                    // a turn `t` samples ago: the read up to it, its corner
                    // (a BLAMP), the read back from it; each edge's place
                    // moves with time, `od` split between the two legs
                    let a = 1.0 - t;
                    for (k, u) in u.iter_mut().enumerate() {
                        if edged(k) {
                            *u += (rr - od[k]) * a;
                        }
                    }
                    if A::EDGES.tracked() {
                        for e in 0..2 {
                            let v = rr - od[e];
                            let ue = &mut u[e];
                            self.cross::<A, true, false>(
                                e,
                                ue,
                                t,
                                (0.0, 0.0),
                                v,
                                ca,
                                &mut h,
                                (&mut held, &mut acc),
                                &mut rep,
                            );
                        }
                    }
                    if B::EDGES.tracked() {
                        for e in 0..2 {
                            let v = rr - od[e + 2];
                            let ue = &mut u[e + 2];
                            self.cross::<B, true, false>(
                                e,
                                ue,
                                t,
                                (0.0, 0.0),
                                v,
                                cb,
                                &mut h,
                                (&mut held, &mut acc),
                                &mut rep,
                            );
                        }
                    }
                    rd = frac(rd + rr * a);
                    let (va, vb) = (ca.map(|l| l.v), [bias(cb[0]), cb[1].v, cb[2].v]);
                    let d = A::slope(va, rd, [u[0], u[1]]) + B::slope(vb, rd, [u[2], u[3]]);
                    dir = -dir;
                    let back = rate(dir);
                    // the slope a sample jumps by the slope a cycle × the
                    // rate's jump (−2·dir·ie unmodulated)
                    let slope = d * (back - rr);
                    if self.apply(t, 0.0, slope) {
                        blamp_into(&mut held, &mut acc, t, slope);
                    }
                    rr = back;
                    for (k, u) in u.iter_mut().enumerate() {
                        if edged(k) {
                            *u += (rr - od[k]) * t;
                        }
                    }
                    rd = frac(rd + rr * t);
                } else {
                    for (k, u) in u.iter_mut().enumerate() {
                        if edged(k) {
                            *u += rr - od[k];
                        }
                    }
                    rd = frac(rd + rr);
                }
            }
            // -0.0: no time offset (`x + -0.0` is `x`)
            if A::EDGES.tracked() {
                for e in 0..2 {
                    let (k, v) = ((rcp[e], ar[e]), rr - od[e]);
                    self.cross::<A, MOD, PH>(
                        e,
                        &mut u[e],
                        -0.0,
                        k,
                        v,
                        ca,
                        &mut h,
                        (&mut held, &mut acc),
                        &mut rep,
                    );
                }
            }
            if B::EDGES.tracked() {
                for e in 0..2 {
                    let (k, v) = ((rcp[e + 2], ar[e + 2]), rr - od[e + 2]);
                    let ue = &mut u[e + 2];
                    self.cross::<B, MOD, PH>(
                        e,
                        ue,
                        -0.0,
                        k,
                        v,
                        cb,
                        &mut h,
                        (&mut held, &mut acc),
                        &mut rep,
                    );
                }
            }
            // the sine reads the read phase (`MOD`), else the clock
            let pr = if MOD { rd } else { p1 };
            let y = A::value([c[0].v, c[1].v, c[2].v], pr, [u[0], u[1]], h)
                + B::value([bias(c[3]), c[4].v, c[5].v], pr, [u[2], u[3]], h);
            if steps && rep[1] != 0.0 {
                // OSC 2 one late: its steps are a jump in OSC 1's next
                // sample, marked there (the last sample's in the first) and
                // listed, up to `PM_JUMPS` a block (past them `correct`
                // corrects them as ever)
                let k = (i + 1) % N;
                let mark = [JUMP - 1.0 - clampf(rep[0] / rep[1], 0.0, 1.0), rep[1]];
                // a FLIP instance's marks are its sub's: AM's OSC 1 lists
                // its steps only (private #660)
                if !FLIP {
                    mk[k] = mark;
                }
                let at = usize::from(PM_JUMPS - self.pm_jumps);
                (self.pm_at[at], self.pm_val[at]) = (k as u8, mark);
                self.pm_jumps -= 1;
            }
            out[i] = held;
            held = y + acc;
            p = p1;
        }
        (self.phase, self.held, self.h, *jit) = (p, held, h, j);
        if MOD {
            (self.read, self.dir) = (rd, dir);
        } else {
            self.read = p;
        }
        if FLIP {
            self.flipped = done;
        }
        for (base, w) in [(0, A::WAVE), (2, B::WAVE)] {
            if let Some(e) = w.edge_slot() {
                self.since[e.min(2)] = [u[base], u[base + 1]];
            }
        }
    }

    /// Edge `e` of wave `K`, `u` the phase since it (`t0` samples before
    /// the sample): if `u` left 0..1, the edge was crossed, corrected at
    /// `t0 + d₁/r` samples ago, forward or backward (an edge outrunning the
    /// phase). `r` is the block's (`1/r` and `|r|/6` in `k`), or with `MOD`
    /// the sample's own, `v`, divided here: a divide a crossing, none a
    /// sample.
    #[inline(always)]
    #[expect(
        clippy::too_many_arguments,
        reason = "the block kernel's inputs, read where they live: bundling them would only be unpacked here"
    )]
    pub(super) fn cross<K: Kind, const MOD: bool, const PH: bool>(
        &mut self,
        e: usize,
        u: &mut f32,
        t0: f32,
        (rcp, ar): (f32, f32),
        v: f32,
        c: [Lin; 3],
        h: &mut f32,
        (held, acc): (&mut f32, &mut f32),
        rep: &mut [f32; 2],
    ) {
        let bits = u.to_bits();
        // in 0..1 below 1's bits; a negative `u` has the sign bit
        if bits < 1.0f32.to_bits() {
            return;
        }
        let ar = if MOD { v.abs() * (1.0 / 6.0) } else { ar };
        if (bits as i32) < 0 {
            let t = clampf(t0 + if MOD { *u / v } else { *u * rcp }, 0.0, 1.0);
            *u += 1.0;
            self.correct::<K, MOD, PH>(e, false, t, c, ar, h, (held, acc), rep);
        } else {
            *u -= 1.0;
            let t = clampf(t0 + if MOD { *u / v } else { *u * rcp }, 0.0, 1.0);
            self.correct::<K, MOD, PH>(e, true, t, c, ar, h, (held, acc), rep);
        }
    }

    /// The crossing's correction at `t`, constants lerped back to it; in
    /// PHASE's OSC 2 (`PH`, no `MOD`), while `pm_jumps` lasts, a step is
    /// summed into `rep` instead, `[Σ s·t, Σ s]`, and marked at the sample's
    /// end (`door::osc2_steps`).
    #[inline(always)]
    #[expect(
        clippy::too_many_arguments,
        reason = "the block kernel's inputs, read where they live: bundling them would only be unpacked here"
    )]
    fn correct<K: Kind, const MOD: bool, const PH: bool>(
        &mut self,
        e: usize,
        fwd: bool,
        t: f32,
        c: [Lin; 3],
        ar: f32,
        h: &mut f32,
        (held, acc): (&mut f32, &mut f32),
        rep: &mut [f32; 2],
    ) {
        let jump = K::jump(c, t, e, fwd, *h);
        if K::FLIPS {
            *h = 1.0 - *h;
        }
        match K::EDGES {
            // a step of ±0, or no edge: nothing to correct
            Edges::Silent | Edges::None => {}
            Edges::Corners => {
                // `ar` is |r|/6: the slope a sample over 6
                let s6 = jump * ar;
                if self.apply(t, 0.0, 6.0 * s6) {
                    blamp6_into(held, acc, t, s6);
                }
            }
            Edges::Steps if PH && !MOD && self.pm_jumps > 0 => {
                rep[0] += jump * t;
                rep[1] += jump;
            }
            Edges::Steps => {
                if self.apply(t, jump, 0.0) {
                    blep_into(held, acc, t, jump);
                }
            }
        }
    }

    /// Whether to correct an edge: always, outside tests.
    #[cfg(not(any(test, feature = "test-support")))]
    #[inline(always)]
    pub(super) fn apply(&mut self, _: f32, _: f32, _: f32) -> bool {
        true
    }

    /// Logs the edge (a silent one, of a wave at weight 0, is neither
    /// logged nor counted); false when uncorrected or the planted skip.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn apply(&mut self, t: f32, step: f32, slope: f32) -> bool {
        if step == 0.0 && slope == 0.0 {
            return true;
        }
        match self.skip {
            Some(0) => {
                self.skip = None;
                return false;
            }
            Some(n) => self.skip = Some(n - 1),
            None => {}
        }
        if self.logged < EDGE_LOG {
            self.log[self.logged] = (t, step, slope);
            self.logged += 1;
        }
        self.correction == Correction::On
    }
}
