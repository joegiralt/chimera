// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::blocks::FormantBlock;
use super::run::sine_at;
use super::{Carry, FormantLane, FormantState, Grain, Grains, PHASE_UNITS, STEP};
use crate::dsp::algo::env::{EnvRun, OpEnv};
use crate::dsp::algo::formant::{GrainPm, Skirt, delay_phase, grain_delay, peak_track};
use crate::dsp::algo::waves::{Table, WaveId};
use crate::hw::BLOCK_SIZE;

impl<'a> Grains<'a> {
    pub(super) fn new(st: FormantState, b: &'a FormantBlock) -> Self {
        Grains {
            st,
            b,
            pm_k: b.pm.0,
            dpm_k: (b.pm.1 - b.pm.0) * STEP,
            sine: WaveId::W1.table(0),
            #[cfg(any(test, feature = "test-support"))]
            cuts: 0,
        }
    }

    /// The links' PM `pm` at this sample's share; the share steps on.
    #[inline(always)]
    pub(super) fn links(&mut self, pm: f32) -> f32 {
        let p = pm * self.pm_k;
        self.pm_k += self.dpm_k;
        p
    }

    /// Each lane's periods behind the newest's start: 0 or 1.
    #[inline(always)]
    fn older(&self) -> [f32; 2] {
        if self.st.newest == 0 {
            [0.0, 1.0]
        } else {
            [1.0, 0.0]
        }
    }

    /// `tick` at the latched SKIRT, chosen per sample (`render_samples`,
    /// the delayed plans' path): out of line, so one copy of the four
    /// serves every lane.
    #[inline(never)]
    pub(super) fn tick_at(&mut self, ph: u32, wrapped: bool, pm: f32, pm_phase: u32) -> f32 {
        match self.b.skirt {
            Skirt::S0 => self.tick::<0>(ph, wrapped, pm, pm_phase),
            Skirt::S1 => self.tick::<1>(ph, wrapped, pm, pm_phase),
            Skirt::S2 => self.tick::<2>(ph, wrapped, pm, pm_phase),
            Skirt::S3 => self.tick::<3>(ph, wrapped, pm, pm_phase),
        }
    }

    /// One sample of both lanes, the raw grain signal (spec § 3): `ph` is
    /// the unmodulated clock after this sample's step, `wrapped` whether
    /// the step carried, `pm` the links' PM (`PHASE_UNITS` a cycle), which
    /// delays each grain within its slack, and `pm_phase` the links' PM
    /// and the feedback, into the carrier.
    #[inline(always)]
    fn tick<const S: u8>(&mut self, ph: u32, wrapped: bool, pm: f32, pm_phase: u32) -> f32 {
        let pm_cycles = pm * (1.0 / PHASE_UNITS);
        if wrapped || self.st.fire_now {
            self.fire(ph, pm_cycles);
        }
        let (t, older) = (clock(ph), self.older());
        let (inc_c, sine) = (self.b.inc_c, self.sine);
        let mut y = 0.0f32;
        for (g, older) in self.st.lanes.iter_mut().zip(older) {
            g.moving::<S>(older, t, pm_cycles, pm_phase, inc_c, sine, &mut y);
        }
        y
    }

    /// A grain starts on the lane that fired less recently, latching the
    /// block's law. `_pm_cycles` is this sample's PM, for the cut count.
    /// Out of line: once a period, and one copy serves every SKIRT (in
    /// line under `span-count`, so `loop_count` counts the spans with it).
    #[cfg_attr(not(feature = "span-count"), inline(never))]
    #[cfg_attr(feature = "span-count", inline(always))]
    fn fire(&mut self, ph: u32, _pm_cycles: f32) {
        let st = &mut self.st;
        let k = 1 - (st.newest as usize & 1);
        #[cfg(any(test, feature = "test-support"))]
        {
            // Two periods since this lane's start.
            let g = &st.lanes[k];
            let o = grain_delay(g.pm.rest, g.pm.h, g.pm.moved(_pm_cycles));
            let x = (clock(ph) - (o - 2.0)) * g.inv_d;
            if g.live && crate::dsp::algo::formant::window(x, self.b.skirt) > 1e-6 {
                self.cuts += 1;
            }
        }
        let b = &self.b;
        // Samples since the wrap, or since the reset's phase 0 (`idle`
        // drops a fire it doesn't run): at most 1, so the carrier's
        // zero sits at the window's centre on the reset grain too (e = 0
        // would lag it a sample and lift a narrow grain's peak past 1).
        let e = ph as f32 * b.inv_inc;
        let reset = st.fire_now;
        st.lanes[k] = Grain {
            // e ≤ 1 and inc_c < 2^31: e·inc_c < 2^32, in u32's range.
            c: b.c0[reset as usize].wrapping_add((e * b.inc_c as f32) as u32),
            inv_d: b.inv_d,
            pm: GrainPm {
                rest: if reset { 0.0 } else { b.h },
                h: b.h,
                inv_h: b.inv_h,
                beta: if reset { -1.0 } else { 0.0 },
            },
            m: b.m,
            live: true,
        };
        st.newest = k as u8;
        st.fire_now = false;
    }
}

impl Grain {
    /// One sample of this lane into `y`, its start `older` periods before
    /// the newest's, `t` periods since the newest's. Delayed within its
    /// slack, never advanced: no grain is cut at any PM depth.
    #[expect(
        clippy::too_many_arguments,
        reason = "the block kernel's inputs, read where they live: bundling them would only be unpacked here"
    )]
    #[inline(always)]
    fn moving<const S: u8>(
        &mut self,
        older: f32,
        t: f32,
        pm_cycles: f32,
        pm_phase: u32,
        inc_c: u32,
        sine: &Table,
        y: &mut f32,
    ) {
        if self.live {
            let f = self.pm.moved(pm_cycles);
            let x = (t - (grain_delay(self.pm.rest, self.pm.h, f) - older)) * self.inv_d;
            if x >= 1.0 {
                self.live = false;
            } else if x > 0.0 {
                let c = self
                    .c
                    .wrapping_add(pm_phase)
                    .wrapping_sub(delay_phase(f, self.m));
                *y += bell::<S>(x) * sine_at(sine, c);
            }
            self.c = self.c.wrapping_add(inc_c);
        }
    }
}

/// Periods since the newest lane's start at clock `ph`.
#[inline(always)]
fn clock(ph: u32) -> f32 {
    ph as f32 * (1.0 / crate::dsp::TWO_POW_32)
}

/// `window(x, S)` on (0, 1): `4x(1 − x)` squared `S + 1` times,
/// straight-line per SKIRT.
#[inline(always)]
fn bell<const S: u8>(x: f32) -> f32 {
    squares::<S>(4.0 * x * (1.0 - x))
}

/// `bell` held to 0 off (0, 1), where `4x(1 − x)` is not positive (and
/// for NaN): `window` with no branch.
#[inline(always)]
fn bell0<const S: u8>(x: f32) -> f32 {
    let u = 4.0 * x * (1.0 - x);
    squares::<S>(if u > 0.0 { u } else { 0.0 })
}

#[inline(always)]
fn squares<const S: u8>(mut u: f32) -> f32 {
    u *= u;
    if S >= 1 {
        u *= u;
    }
    if S >= 2 {
        u *= u;
    }
    if S >= 3 {
        u *= u;
    }
    u
}

/// A formant operator's ramps beyond a table's: FDBK into the carrier,
/// the carrier ratio, and the modulator gain tracking its peak bound.
#[derive(Clone, Copy)]
pub(super) struct FormantRamps {
    fb: f32,
    dfb: f32,
    c_ratio: f32,
    dc_ratio: f32,
    gm: f32,
    bound: f32,
    dbound: f32,
    floor: f32,
}

impl FormantRamps {
    pub(super) fn new(b: &FormantBlock) -> Self {
        let fb = |c: f32| c * 0.5 * PHASE_UNITS;
        FormantRamps {
            fb: fb(b.feedback.0),
            dfb: (fb(b.feedback.1) - fb(b.feedback.0)) * STEP,
            c_ratio: b.c_ratio.0,
            dc_ratio: (b.c_ratio.1 - b.c_ratio.0) * STEP,
            gm: b.gm.g,
            bound: b.gm.u,
            dbound: b.gm.du,
            floor: b.gm.floor,
        }
    }

    /// This sample's feedback weight; the ramp steps on.
    #[inline(always)]
    pub(super) fn feedback(&mut self) -> f32 {
        let f = self.fb;
        self.fb += self.dfb;
        f
    }

    /// This sample's modulator gain; it tracks the next sample's bound.
    #[inline(always)]
    pub(super) fn gm(&mut self) -> f32 {
        let g = self.gm;
        self.bound += self.dbound;
        self.gm = peak_track(g, self.bound, self.floor);
        g
    }

    /// The carrier's weight this sample; the ratio steps on.
    #[inline(always)]
    pub(super) fn weight(&mut self, carrier: f32) -> f32 {
        let w = carrier * self.c_ratio;
        self.c_ratio += self.dc_ratio;
        w
    }
}

impl Carry {
    /// The carrier's PM this sample: the links' `pm` and the feedback.
    #[inline(always)]
    fn pm_phase(&mut self, pm: f32) -> u32 {
        let pm_c = pm + self.r.feedback() * (self.prev + self.hist);
        (pm_c as i32 as u32) << 8
    }

    /// One sample's output from the raw grain sum `raw`, as every path
    /// ends it: envelope, gain and modulator gain, into `dst` and the
    /// carrier sum.
    #[inline(always)]
    fn out(&mut self, raw: f32, run: &mut EnvRun, env: &mut OpEnv, dst: &mut f32, acc: &mut f32) {
        let y = raw * run.step(env) * self.gain * self.r.gm();
        self.gain += self.dgain;
        self.hist = self.prev;
        self.prev = y;
        *dst = y;
        *acc += self.r.weight(self.carrier) * y;
        self.carrier += self.dcarrier;
    }
}

/// The per-sample formant path (Tasks 10–11): the reference the spans
/// match bit for bit.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn formant_tick_ref<const S: u8>(
    st: &mut FormantLane,
    pm: &[f32; BLOCK_SIZE],
    env: &mut OpEnv,
    dst: &mut [f32; BLOCK_SIZE],
    acc: &mut [f32; BLOCK_SIZE],
) {
    let (x, mut run) = (st, env.run());
    for s in 0..BLOCK_SIZE {
        let (ph, wrapped) = x.phase.overflowing_add(x.inc);
        x.phase = ph;
        let pm = x.g.links(pm[s]);
        let pm_phase = x.c.pm_phase(pm);
        let raw = x.g.tick::<S>(ph, wrapped, pm, pm_phase);
        x.c.out(raw, &mut run, env, &mut dst[s], &mut acc[s]);
    }
    env.store(run);
}

/// A formant operator's block with links, sample by sample (spec § 3): its
/// lanes' delays move with the PM, so `Grains::tick_at` runs each sample,
/// the SKIRT chosen there (one copy, shared with `render_samples`). Bit
/// for bit `formant_tick_ref`.
#[cfg_attr(feature = "span-count", inline(never))]
pub(super) fn run_moving(
    st: &mut FormantLane,
    pm: &[f32; BLOCK_SIZE],
    env: &mut OpEnv,
    dst: &mut [f32; BLOCK_SIZE],
    acc: &mut [f32; BLOCK_SIZE],
) {
    let (x, mut run) = (st, env.run());
    for ((&pm, d), a) in pm.iter().zip(dst).zip(acc) {
        let (ph, wrapped) = x.phase.overflowing_add(x.inc);
        x.phase = ph;
        let p = x.g.links(pm);
        let pm_phase = x.c.pm_phase(p);
        let raw = x.g.tick_at(ph, wrapped, p, pm_phase);
        x.c.out(raw, &mut run, env, d, a);
    }
    env.store(run);
}

/// A formant operator's block with no links, in spans between grain
/// starts (spec § 3, Task 11b), bit for bit `formant_tick_ref`: each span
/// starts at a wrap (its fire) or the block's start, and no wrap falls
/// inside one, so the lanes are fixed through it.
#[cfg_attr(feature = "span-count", inline(never))]
pub(super) fn run_formant<const S: u8>(
    st: &mut FormantLane,
    env: &mut OpEnv,
    dst: &mut [f32; BLOCK_SIZE],
    acc: &mut [f32; BLOCK_SIZE],
) {
    let (x, mut run) = (st, env.run());
    let mut s = 0;
    while s < BLOCK_SIZE {
        let (ph, wrapped) = x.phase.overflowing_add(x.inc);
        // Samples after `s` before the next wrap: none with no clock.
        let room = (u32::MAX - ph).checked_div(x.inc).unwrap_or(u32::MAX);
        let end = BLOCK_SIZE.min(s + 1 + room.min(BLOCK_SIZE as u32) as usize);
        if wrapped || x.g.st.fire_now {
            x.g.fire(ph, 0.0);
        }
        still_span::<S>(x, &mut run, env, dst, acc, s, end, ph);
        // The clock at the span's last sample.
        x.phase = ph.wrapping_add(((end - 1 - s) as u32).wrapping_mul(x.inc));
        s = end;
    }
    env.store(run);
}

/// Samples `s..end` of a span with no links, `ph` the clock at `s`. With
/// no PM each lane's delay is fixed for its grain, so its window position
/// `x` only rises through the span, and `bell0` opens and closes it with
/// no test. A closed lane runs at `x` 0: silent.
#[expect(
    clippy::too_many_arguments,
    reason = "the block kernel's inputs, read where they live: bundling them would only be unpacked here"
)]
#[inline(always)]
fn still_span<const S: u8>(
    x: &mut FormantLane,
    run: &mut EnvRun,
    env: &mut OpEnv,
    dst: &mut [f32; BLOCK_SIZE],
    acc: &mut [f32; BLOCK_SIZE],
    s: usize,
    end: usize,
    ph: u32,
) {
    let (inc, inc_c, sine) = (x.inc, x.g.b.inc_c, x.g.sine);
    // Per lane: its delay less its lag `q`, its `1/D` and its carrier,
    // as `moving` reads them at no PM, bit for bit: `pm` is +0, so `g` is
    // `delay_shape(β) − β`, +0 at β 0 and −1 (exact), the delay `rest +
    // h·0` is `rest` and `delay_phase(+0, m)` is 0.
    let older = x.g.older();
    let at = |k: usize| {
        let g = &x.g.st.lanes[k];
        if g.live {
            (g.pm.rest - older[k], g.inv_d, g.c)
        } else {
            (0.0, 0.0, 0)
        }
    };
    let ((q0, i0, mut c0), (q1, i1, mut c1)) = (at(0), at(1));
    let mut c = x.c;
    // `s..end` lies in the block: `get` keeps a panic out of the loop.
    let (Some(dst), Some(acc)) = (dst.get_mut(s..end), acc.get_mut(s..end)) else {
        return;
    };
    let mut p = ph;
    for (d, a) in dst.iter_mut().zip(acc) {
        let pm_phase = c.pm_phase(0.0);
        let t = clock(p);
        let mut y = 0.0f32;
        y += bell0::<S>((t - q0) * i0) * sine_at(sine, c0.wrapping_add(pm_phase));
        y += bell0::<S>((t - q1) * i1) * sine_at(sine, c1.wrapping_add(pm_phase));
        (c0, c1) = (c0.wrapping_add(inc_c), c1.wrapping_add(inc_c));
        c.out(y, run, env, d, a);
        p = p.wrapping_add(inc);
    }
    x.c = c;
    // Each live lane stepped every sample; closed if its last `x` reached
    // 1 (`x` rises, so it closed there or before, and is not read again).
    let last = clock(ph.wrapping_add(((end - 1 - s) as u32).wrapping_mul(inc)));
    let n = ((end - s) as u32).wrapping_mul(inc_c);
    for (g, (q, i)) in x.g.st.lanes.iter_mut().zip([(q0, i0), (q1, i1)]) {
        if g.live {
            g.c = g.c.wrapping_add(n);
            // Not `<`: a NaN read keeps the lane live, as the per-sample path does.
            #[expect(
                clippy::neg_cmp_op_on_partial_ord,
                reason = "`!(x >= 1)` is true for a NaN too: a NaN ends the grain"
            )]
            {
                g.live = !((last - q) * i >= 1.0);
            }
        }
    }
}
