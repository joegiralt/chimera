// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Link, OpState, PHASE_UNITS, Row, SAMPLE_SCALE};
use crate::dsp::algo::env::{EnvRun, OpEnv};
use crate::dsp::algo::plan::OPS;
use crate::dsp::algo::waves::{Table, WAVE_LEN, WaveId};
use crate::hw::BLOCK_SIZE;
use core::mem::MaybeUninit;

pub(super) fn from_fn<'a, F: FnMut(usize) -> Link<'a>, const N: usize>(f: F) -> [Link<'a>; N] {
    core::array::from_fn(f)
}

pub(super) fn pick2(env: &mut [OpEnv; OPS], a: usize, b: usize) -> (&mut OpEnv, &mut OpEnv) {
    let (lo, hi) = env.split_at_mut(a.max(b));
    let (x, y) = (&mut lo[a.min(b)], &mut hi[0]);
    if a < b { (x, y) } else { (y, x) }
}

/// One sample of one operator, exactly as `render_samples` does it. With
/// `PM` false (no link, FEEDBACK 0) the PM is left out: `0 · x` is ±0 or
/// NaN, and either casts to phase 0. With `ONE` the operator reads `lo`
/// alone (`one_table`). The increment then steps by `dinc`
/// (private #164), 0 but under a fast pitch route.
#[inline(always)]
fn tick<const N: usize, const PM: bool, const ONE: bool>(
    st: &mut OpState,
    links: &mut [Link; N],
    env: &mut EnvRun,
    env_mem: &mut OpEnv,
    s: usize,
) -> f32 {
    st.phase = st.phase.wrapping_add(st.inc);
    st.inc = st.inc.wrapping_add_signed(st.dinc);
    let p = if PM {
        let mut pm = st.feedback * (st.prev + st.hist);
        for l in links.iter_mut() {
            pm += l.w * l.src[s];
            l.w += l.dw;
        }
        st.phase.wrapping_add((pm as i32 as u32) << 8)
    } else {
        st.phase
    };
    let wave = if ONE {
        read_one(st.lo, p)
    } else {
        read(st.lo, st.hi, st.xfade, p)
    };
    let y = wave * env.step(env_mem) * st.gain;
    st.gain += st.dgain;
    if !ONE {
        st.xfade += st.dxfade;
    }
    st.hist = st.prev;
    st.prev = y;
    y
}

#[cfg_attr(not(feature = "span-count"), inline(always))]
#[cfg_attr(feature = "span-count", inline(never))]
pub(super) fn run_one<const N: usize, const PM: bool, const ONE: bool>(
    st: &mut OpState,
    mut links: [Link; N],
    env: &mut OpEnv,
    dst: &mut Row,
    acc: &mut [f32; BLOCK_SIZE],
) {
    let (mut x, mut run) = (*st, env.run());
    for s in 0..BLOCK_SIZE {
        let y = tick::<N, PM, ONE>(&mut x, &mut links, &mut run, env, s);
        dst[s] = MaybeUninit::new(y);
        acc[s] += x.carrier * y;
        x.carrier += x.dcarrier;
    }
    *st = x;
    env.store(run);
}

type PairLane<'a, 'b, const N: usize> =
    (&'b mut OpState, [Link<'a>; N], &'b mut OpEnv, &'b mut Row);

/// Two operators that don't read each other, interleaved so their chains
/// overlap; `a` still sums into `acc` first.
#[inline(always)]
pub(super) fn run_pair<const N: usize, const M: usize, const ONE: bool>(
    a: PairLane<N>,
    b: PairLane<M>,
    acc: &mut [f32; BLOCK_SIZE],
) {
    let (sa, mut la, ea, da) = a;
    let (sb, mut lb, eb, db) = b;
    let (mut x, mut rx) = (*sa, ea.run());
    let (mut y, mut ry) = (*sb, eb.run());
    for s in 0..BLOCK_SIZE {
        let ya = tick::<N, true, ONE>(&mut x, &mut la, &mut rx, ea, s);
        let yb = tick::<M, true, ONE>(&mut y, &mut lb, &mut ry, eb, s);
        da[s] = MaybeUninit::new(ya);
        db[s] = MaybeUninit::new(yb);
        acc[s] += x.carrier * ya;
        acc[s] += y.carrier * yb;
        x.carrier += x.dcarrier;
        y.carrier += y.dcarrier;
    }
    *sa = x;
    *sb = y;
    ea.store(rx);
    eb.store(ry);
}

const _: () = assert!(cfg!(target_endian = "little") && WAVE_LEN == 256);

/// Samples `i` and `i + 1` in one 32-bit load.
#[inline(always)]
fn pair(t: &Table, i: usize) -> (f32, f32) {
    let i = i & (WAVE_LEN - 1);
    // SAFETY: `i + 1 <= WAVE_LEN`, so the four bytes read lie inside the
    // `WAVE_LEN + 1` samples of `t`; the read is unaligned, which every
    // target (Cortex-M7 included) allows.
    let w = unsafe { t.as_ptr().add(i).cast::<u32>().read_unaligned() };
    (w as u16 as i16 as f32, (w as i32 >> 16) as f32)
}

/// W1 at mip 0, interpolated, at unit scale: a noise band's centre.
pub fn sine(p: u32) -> f32 {
    sine_at(WaveId::W1.table(0), p)
}

#[inline(always)]
pub(super) fn sine_at(t: &Table, p: u32) -> f32 {
    let f = (p & 0x00ff_ffff) as f32 * (1.0 / PHASE_UNITS);
    let (a, b) = pair(t, (p >> 24) as usize);
    (a + (b - a) * f) * SAMPLE_SCALE
}

/// `read` where the second table changes nothing (`one_table`): `a + (a −
/// a)·xfade` and `a + (h − a)·0` are `a`, bit for bit (`a` is never −0: it
/// sums from an integer).
#[inline(always)]
pub(super) fn read_one(lo: &Table, p: u32) -> f32 {
    let f = (p & 0x00ff_ffff) as f32 * (1.0 / PHASE_UNITS);
    let (a, b) = pair(lo, (p >> 24) as usize);
    a + (b - a) * f
}

#[inline(always)]
pub(super) fn read(lo: &Table, hi: &Table, xfade: f32, p: u32) -> f32 {
    let i = (p >> 24) as usize;
    let f = (p & 0x00ff_ffff) as f32 * (1.0 / PHASE_UNITS);
    let (l0, l1) = pair(lo, i);
    let (h0, h1) = pair(hi, i);
    let a = l0 + (l1 - l0) * f;
    a + (h0 + (h1 - h0) * f - a) * xfade
}
