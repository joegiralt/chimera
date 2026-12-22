// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The per-sample loop: six phase-modulation operators on an `EvalPlan`.

use crate::dsp::algo::env::OpEnv;
use crate::dsp::algo::formant::{GrainPm, Skirt};
use crate::dsp::algo::kinds::OpKind;
use crate::dsp::algo::noise::noise_seed;
use crate::dsp::algo::plan::{EvalPlan, MAX_EDGES, OPS, blend};
use crate::dsp::algo::waves::Table;
use crate::hw::BLOCK_SIZE;
use crate::taps::{TapOp, TapRows};
use core::mem::MaybeUninit;

mod blocks;
mod formant;
mod noise;
mod run;

pub use blocks::{FormantBlock, KindBlock, NoiseBlock, OpBlock};
use blocks::{is_table, reads_one, silent, tables};
#[cfg(any(test, feature = "test-support"))]
use formant::formant_tick_ref;
use formant::{FormantRamps, run_formant, run_moving};
use noise::run_noise;
pub use run::sine;
pub(crate) use run::read;
use run::{from_fn, pick2, run_one, run_pair};

/// Phase swing, in cycles, of a full-scale modulator at weight 1.
pub const PM_CYCLES: f32 = 4.0;
const PHASE_UNITS: f32 = 16_777_216.0;
const PM_SCALE: f32 = PM_CYCLES * PHASE_UNITS;
pub const SAMPLE_SCALE: f32 = 1.0 / 32_767.0;

/// Each operator's own state beyond its phase.
#[derive(Clone, Copy, Debug)]
enum KindState {
    Table,
    Noise { y1: f32, y2: f32 },
    Formant(FormantState),
}

impl KindState {
    /// The poles: closed (0) on any state but noise's.
    fn poles(self) -> (f32, f32) {
        match self {
            KindState::Noise { y1, y2 } => (y1, y2),
            KindState::Table | KindState::Formant(_) => (0.0, 0.0),
        }
    }

    /// The lanes: closed on any state but a formant's.
    fn grains(self) -> FormantState {
        match self {
            KindState::Formant(f) => f,
            KindState::Table | KindState::Noise { .. } => FormantState::CLOSED,
        }
    }
}

/// A formant lane: one grain, latched at its start (Ruling 5).
#[derive(Clone, Copy, Debug)]
struct Grain {
    c: u32,
    inv_d: f32,
    pm: GrainPm,
    m: u32,
    live: bool,
}

/// Two lanes, alternating: each wrap restarts the one that fired less
/// recently, two periods after its last start.
#[derive(Clone, Copy, Debug)]
struct FormantState {
    lanes: [Grain; 2],
    newest: u8,
    /// Fire lane 0 on the next sample, at no delay (I2): set by `reset`,
    /// with the phase at 0.
    fire_now: bool,
}

impl FormantState {
    const DEAD: Grain = Grain {
        c: 0,
        inv_d: 0.0,
        pm: GrainPm {
            rest: 0.0,
            h: 0.0,
            inv_h: 0.0,
            beta: 0.0,
        },
        m: 0,
        live: false,
    };

    const CLOSED: FormantState = FormantState {
        lanes: [Self::DEAD; 2],
        newest: 1,
        fire_now: false,
    };
}

#[derive(Clone, Copy, Debug)]
pub struct KernelBlock<'a> {
    pub plan: &'a EvalPlan,
    pub ops: [OpBlock; OPS],
    pub morph_from: f32,
    pub morph_to: f32,
    pub norm_from: f32,
    pub norm_to: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Kernel {
    phase: [u32; OPS],
    /// Each operator's latest output (eight slots: an index masked with 7
    /// needs no bounds check).
    out: [f32; 8],
    /// The output before that, for feedback averaged over two samples.
    hist: [f32; OPS],
    /// Each operator's xorshift state: seeded per voice, never reset.
    rng: [u32; OPS],
    state: [KindState; OPS],
    /// Restarts that found their lane's window still open.
    #[cfg(any(test, feature = "test-support"))]
    cuts: u32,
    /// Formants on `formant_tick_ref`, the spans' reference.
    #[cfg(any(test, feature = "test-support"))]
    per_sample: bool,
}

#[derive(Clone, Copy)]
struct Lane<'a> {
    op: usize,
    phase: u32,
    inc: u32,
    /// The increment's step a sample (`render_ramped`), 0 held.
    dinc: i32,
    gain: f32,
    dgain: f32,
    carrier: f32,
    dcarrier: f32,
    feedback: f32,
    hist: f32,
    src: Src<'a>,
    edges: (usize, usize),
    env: OpEnv,
}

/// What a lane reads: its tables or its noise.
#[derive(Clone, Copy)]
enum Src<'a> {
    Table {
        xfade: f32,
        dxfade: f32,
        lo: &'static Table,
        hi: &'static Table,
    },
    Noise(Noise),
    Formant(Grains<'a>, FormantRamps),
}

impl Default for Kernel {
    fn default() -> Self {
        Self::new()
    }
}

impl Kernel {
    pub const fn new() -> Self {
        let mut k = Self {
            phase: [0; OPS],
            out: [0.0; 8],
            hist: [0.0; OPS],
            rng: [0; OPS],
            state: [KindState::Table; OPS],
            #[cfg(any(test, feature = "test-support"))]
            cuts: 0,
            #[cfg(any(test, feature = "test-support"))]
            per_sample: false,
        };
        k.seed(0);
        k
    }

    /// Every operator's noise from voice `voice`'s seeds.
    pub const fn seed(&mut self, voice: u8) {
        let mut op = 0;
        while op < OPS {
            self.rng[op] = noise_seed(voice, op);
            op += 1;
        }
    }

    /// Operator `op` starts afresh as `kind`, closed: noise's poles at 0,
    /// its generator running on; a formant's lanes closed, its first grain
    /// firing on the next sample.
    pub fn reset(&mut self, op: usize, kind: OpKind) {
        self.phase[op] = 0;
        self.out[op] = 0.0;
        self.hist[op] = 0.0;
        self.state[op] = match kind {
            OpKind::Noise => KindState::Noise { y1: 0.0, y2: 0.0 },
            OpKind::Formant => KindState::Formant(FormantState {
                fire_now: true,
                ..FormantState::CLOSED
            }),
            OpKind::Table(_) => KindState::Table,
        };
    }

    /// Restarts so far that found their lane's window open.
    #[cfg(any(test, feature = "test-support"))]
    pub fn grain_cuts(&self) -> u32 {
        self.cuts
    }

    /// Formant operators render on the per-sample reference from now on.
    #[cfg(any(test, feature = "test-support"))]
    pub fn formants_per_sample(&mut self) {
        self.per_sample = true;
    }

    /// `blk.plan` must come from `EvalPlan::build` unchanged; see `EvalPlan`.
    /// Each wanted tap's row takes its op's output, clamped to ±1.
    pub fn render(
        &mut self,
        blk: &KernelBlock,
        env: &mut [OpEnv; OPS],
        out: &mut [f32; BLOCK_SIZE],
        taps: &mut TapRows,
    ) {
        if blk.plan.delayed == 0 {
            // A block whose ops gain from the no-PM loop gets its own
            // `render_ops`: the arm alone cost every other loop in it a
            // register reload. One of single-table ops too (ADR 0362).
            if reads_one(&blk.ops) {
                self.render_ops::<true, true>(blk, &STEADY, env, out, taps);
            } else if skip_pm_gains(blk) {
                self.render_ops::<true, false>(blk, &STEADY, env, out, taps);
            } else {
                self.render_ops::<false, false>(blk, &STEADY, env, out, taps);
            }
        } else {
            self.render_samples(blk, &STEADY, env, out, taps);
        }
    }

    /// `render` with each table operator's increment ramping by `dinc[op]`
    /// a sample (signed, wrapping), from its `inc` on the first (private #164): a fast
    /// route on the voice's pitch. A noise or formant operator reads 0.
    /// Every loop adds the step, 0 under `render`: one loop for both, so
    /// all zeros renders as `render`, bit for bit.
    pub fn render_ramped(
        &mut self,
        blk: &KernelBlock,
        dinc: &[i32; OPS],
        env: &mut [OpEnv; OPS],
        out: &mut [f32; BLOCK_SIZE],
        taps: &mut TapRows,
    ) {
        if blk.plan.delayed == 0 {
            self.render_ops::<false, false>(blk, dinc, env, out, taps);
        } else {
            self.render_samples(blk, dinc, env, out, taps);
        }
    }

    /// Operator-major: every link runs forward, so each operator renders
    /// its whole block in turn with its state and link weights in
    /// registers. The same operations in the same order as
    /// `render_samples`, so the output is identical.
    fn render_ops<const FREE: bool, const ONE: bool>(
        &mut self,
        blk: &KernelBlock,
        dinc: &[i32; OPS],
        env: &mut [OpEnv; OPS],
        out: &mut [f32; BLOCK_SIZE],
        taps: &mut TapRows,
    ) {
        let plan = blk.plan;
        let dm = (blk.morph_to - blk.morph_from) * STEP;
        let mut pos = [0usize; OPS];
        for (k, &op) in plan.order.iter().enumerate() {
            pos[op as usize % OPS] = k;
        }
        // Row `k` holds the block of the operator `k`-th in the order. Each
        // turn writes its own rows whole before `k` passes them: a silent
        // op's zeros, a noise or formant row zeroed first, a single table
        // op's every sample (`run_one`), a pair's both rows (`run_pair`, or
        // zeros in the match's catch-all). So no row is cleared twice.
        let mut bufs: [Row; OPS] = [[MaybeUninit::uninit(); BLOCK_SIZE]; OPS];
        out.fill(0.0);
        let mut k = 0;
        while k < OPS {
            let a = plan.order[k] as usize % OPS;
            if silent(&blk.ops[a]) {
                self.idle(&blk.ops[a], dinc[a], a, &mut env[a]);
                bufs[k] = [MaybeUninit::new(0.0); BLOCK_SIZE];
                k += 1;
                continue;
            }
            let n = plan.starts[k + 1].saturating_sub(plan.starts[k]) as usize;
            let (done, rest) = bufs.split_at_mut(k);
            // SAFETY: the rows before `k` are written: every turn writes the
            // rows it passes whole, on each of its paths (above), the pair
            // match's catch-all included.
            let done = unsafe { written(done) };
            let link = |i: usize| {
                let e = plan.edges[plan.starts[k] as usize + i];
                Link {
                    w: blend(e.a, e.b, blk.morph_from) * PM_SCALE,
                    dw: (e.b - e.a) * dm * PM_SCALE,
                    src: &done[pos[e.src as usize]],
                }
            };
            if let KindBlock::Noise(nb) = &blk.ops[a].kind {
                let links: [Option<Link>; 5] = core::array::from_fn(|i| (i < n).then(|| link(i)));
                self.noise_op(
                    blk,
                    a,
                    dm,
                    nb,
                    &links,
                    &mut env[a],
                    zeroed(&mut rest[0]),
                    out,
                );
                k += 1;
                continue;
            }
            if let KindBlock::Formant(fb) = &blk.ops[a].kind {
                let links: [Option<Link>; 5] = core::array::from_fn(|i| (i < n).then(|| link(i)));
                self.formant_op(
                    blk,
                    a,
                    dm,
                    fb,
                    &links,
                    &mut env[a],
                    zeroed(&mut rest[0]),
                    out,
                );
                k += 1;
                continue;
            }
            let mut x = self.lane(blk, a, dm, dinc[a]);
            let pair = k + 1 < OPS
                && n <= 2
                && is_table(&blk.ops[plan.order[k + 1] as usize % OPS])
                && !silent(&blk.ops[plan.order[k + 1] as usize % OPS])
                && {
                    let m = plan.starts[k + 2].saturating_sub(plan.starts[k + 1]) as usize;
                    let from_a = plan.edges[plan.starts[k + 1] as usize..]
                        .iter()
                        .take(m)
                        .any(|e| e.src as usize == a);
                    m <= 2 && !from_a
                };
            if pair {
                let b = plan.order[k + 1] as usize % OPS;
                let mut y = self.lane(blk, b, dm, dinc[b]);
                let m = plan.starts[k + 2].saturating_sub(plan.starts[k + 1]) as usize;
                let link_b = |i: usize| {
                    let e = plan.edges[plan.starts[k + 1] as usize + i];
                    Link {
                        w: blend(e.a, e.b, blk.morph_from) * PM_SCALE,
                        dw: (e.b - e.a) * dm * PM_SCALE,
                        src: &done[pos[e.src as usize]],
                    }
                };
                let (row_a, row_b) = rest.split_at_mut(1);
                let (ea, eb) = pick2(env, a, b);
                let (da, db) = (&mut row_a[0], &mut row_b[0]);
                macro_rules! pair {
                    ($($n:literal $m:literal)*) => {
                        match (n, m) {
                            $(($n, $m) => run_pair::<$n, $m, ONE>(
                                (&mut x, from_fn(link), ea, da),
                                (&mut y, from_fn(link_b), eb, db),
                                out,
                            ),)*
                            // `pair` holds `n, m <= 2`, so never; if it
                            // did, both rows still come out written.
                            _ => {
                                *da = [MaybeUninit::new(0.0); BLOCK_SIZE];
                                *db = [MaybeUninit::new(0.0); BLOCK_SIZE];
                            }
                        }
                    };
                }
                pair!(0 0 0 1 0 2 1 0 1 1 1 2 2 0 2 1 2 2);
                self.keep(b, &y);
                k += 2;
            } else {
                let d = &mut rest[0];
                let e = &mut env[a];
                match n {
                    0 if FREE && x.feedback == 0.0 => {
                        run_one::<0, false, ONE>(&mut x, from_fn(link), e, d, out)
                    }
                    0 => run_one::<0, true, ONE>(&mut x, from_fn(link), e, d, out),
                    1 => run_one::<1, true, ONE>(&mut x, from_fn(link), e, d, out),
                    2 => run_one::<2, true, ONE>(&mut x, from_fn(link), e, d, out),
                    3 => run_one::<3, true, ONE>(&mut x, from_fn(link), e, d, out),
                    4 => run_one::<4, true, ONE>(&mut x, from_fn(link), e, d, out),
                    _ => run_one::<5, true, ONE>(&mut x, from_fn(link), e, d, out),
                }
                k += 1;
            }
            self.keep(a, &x);
        }
        // SAFETY: every row is written: `k` passed them all, and each turn
        // wrote the rows it passed on every path (the loop's comment).
        let bufs = unsafe { written(&bufs) };
        for (op, row) in TapOp::ALL.iter().zip(taps.rows_mut()) {
            if let Some(row) = row {
                for (r, &y) in row.iter_mut().zip(&bufs[pos[op.op_index()]]) {
                    *r = tap_sample(y);
                }
            }
        }
        let mut norm = blk.norm_from;
        let dnorm = (blk.norm_to - blk.norm_from) * STEP;
        for s in out.iter_mut() {
            *s *= norm;
            norm += dnorm;
        }
    }

    /// A table operator's lane (`render_ops` sends noise to `noise_lane`).
    #[inline(always)]
    fn lane(&self, blk: &KernelBlock, op: usize, dm: f32, dinc: i32) -> OpState {
        let (plan, o) = (blk.plan, &blk.ops[op]);
        let (lo, hi, xfade_from, xfade_to) = tables(o);
        OpState {
            phase: self.phase[op],
            inc: o.inc,
            dinc,
            gain: o.gain_from,
            dgain: (o.gain_to - o.gain_from) * STEP,
            carrier: blend(plan.carrier_a[op], plan.carrier_b[op], blk.morph_from),
            dcarrier: (plan.carrier_b[op] - plan.carrier_a[op]) * dm,
            feedback: o.feedback * 0.5 * PHASE_UNITS,
            prev: self.out[op],
            hist: self.hist[op],
            xfade: xfade_from,
            dxfade: (xfade_to - xfade_from) * STEP,
            lo,
            hi,
        }
    }

    #[inline(always)]
    fn noise_lane(&self, blk: &KernelBlock, op: usize, dm: f32, nb: &NoiseBlock) -> NoiseState {
        let (plan, o) = (blk.plan, &blk.ops[op]);
        NoiseState {
            phase: self.phase[op],
            inc: o.inc,
            gain: o.gain_from,
            dgain: (o.gain_to - o.gain_from) * STEP,
            carrier: blend(plan.carrier_a[op], plan.carrier_b[op], blk.morph_from),
            dcarrier: (plan.carrier_b[op] - plan.carrier_a[op]) * dm,
            prev: self.out[op],
            hist: self.hist[op],
            n: Noise::new(self.rng[op], self.state[op].poles(), nb),
        }
    }

    /// A noise operator's block: its links summed first, in the order
    /// `tick` adds them, then `run_noise`. Out of line, so its row stays
    /// off the callers' frames.
    #[inline(never)]
    #[expect(
        clippy::too_many_arguments,
        reason = "the block kernel's inputs, read where they live: bundling them would only be unpacked here"
    )]
    fn noise_op(
        &mut self,
        blk: &KernelBlock,
        op: usize,
        dm: f32,
        nb: &NoiseBlock,
        links: &[Option<Link>; 5],
        env: &mut OpEnv,
        dst: &mut [f32; BLOCK_SIZE],
        acc: &mut [f32; BLOCK_SIZE],
    ) {
        let mut x = self.noise_lane(blk, op, dm, nb);
        if links[0].is_some() {
            run_noise::<1>(&mut x, &link_sum(links), env, dst, acc);
        } else {
            run_noise::<0>(&mut x, &ZEROS, env, dst, acc);
        }
        self.keep_noise(op, &x);
    }

    /// A formant operator's block: with links, their sum first, in the
    /// order `tick` adds them, then `run_moving`; with none, `run_formant`
    /// at the latched SKIRT. Out of line, so its row stays off the
    /// callers' frames; four span variants and one moving loop.
    #[inline(never)]
    #[expect(
        clippy::too_many_arguments,
        reason = "the block kernel's inputs, read where they live: bundling them would only be unpacked here"
    )]
    fn formant_op(
        &mut self,
        blk: &KernelBlock,
        op: usize,
        dm: f32,
        fb: &FormantBlock,
        links: &[Option<Link>; 5],
        env: &mut OpEnv,
        dst: &mut [f32; BLOCK_SIZE],
        acc: &mut [f32; BLOCK_SIZE],
    ) {
        let linked = links[0].is_some();
        let sum;
        let pm = if linked {
            sum = link_sum(links);
            &sum
        } else {
            &ZEROS
        };
        let mut x = self.formant_lane(blk, op, dm, fb);
        #[cfg(any(test, feature = "test-support"))]
        if self.per_sample {
            match fb.skirt {
                Skirt::S0 => formant_tick_ref::<0>(&mut x, pm, env, dst, acc),
                Skirt::S1 => formant_tick_ref::<1>(&mut x, pm, env, dst, acc),
                Skirt::S2 => formant_tick_ref::<2>(&mut x, pm, env, dst, acc),
                Skirt::S3 => formant_tick_ref::<3>(&mut x, pm, env, dst, acc),
            }
            self.keep_formant(op, &x);
            return;
        }
        match (linked, fb.skirt) {
            (true, _) => run_moving(&mut x, pm, env, dst, acc),
            (false, Skirt::S0) => run_formant::<0>(&mut x, env, dst, acc),
            (false, Skirt::S1) => run_formant::<1>(&mut x, env, dst, acc),
            (false, Skirt::S2) => run_formant::<2>(&mut x, env, dst, acc),
            (false, Skirt::S3) => run_formant::<3>(&mut x, env, dst, acc),
        }
        self.keep_formant(op, &x);
    }

    #[inline(always)]
    fn formant_lane<'a>(
        &self,
        blk: &KernelBlock,
        op: usize,
        dm: f32,
        fb: &'a FormantBlock,
    ) -> FormantLane<'a> {
        let (plan, o) = (blk.plan, &blk.ops[op]);
        FormantLane {
            phase: self.phase[op],
            inc: o.inc,
            c: Carry {
                gain: o.gain_from,
                dgain: (o.gain_to - o.gain_from) * STEP,
                carrier: blend(plan.carrier_a[op], plan.carrier_b[op], blk.morph_from),
                dcarrier: (plan.carrier_b[op] - plan.carrier_a[op]) * dm,
                prev: self.out[op],
                hist: self.hist[op],
                r: FormantRamps::new(fb),
            },
            g: Grains::new(self.state[op].grains(), fb),
        }
    }

    #[inline(always)]
    fn keep_formant(&mut self, op: usize, st: &FormantLane) {
        self.phase[op] = st.phase;
        self.out[op] = st.c.prev;
        self.hist[op] = st.c.hist;
        self.keep_grains(op, &st.g);
    }

    fn keep_grains(&mut self, op: usize, g: &Grains) {
        self.state[op] = KindState::Formant(g.st);
        #[cfg(any(test, feature = "test-support"))]
        {
            self.cuts += g.cuts;
        }
    }

    #[inline(always)]
    fn keep_noise(&mut self, op: usize, st: &NoiseState) {
        self.phase[op] = st.phase;
        self.out[op] = st.prev;
        self.hist[op] = st.hist;
        self.keep_poles(op, &st.n);
    }

    fn keep_poles(&mut self, op: usize, n: &Noise) {
        self.rng[op] = n.rng;
        self.state[op] = KindState::Noise { y1: n.y1, y2: n.y2 };
    }

    /// An operator silent all block outputs zeros (its row stays 0), so
    /// only its phase and envelope move; the output is unchanged. A
    /// formant's lanes close, and a reset's first grain waits for the wrap.
    fn idle(&mut self, o: &OpBlock, dinc: i32, op: usize, env: &mut OpEnv) {
        if let KindState::Formant(f) = &mut self.state[op] {
            *f = FormantState::CLOSED;
        }
        // A held envelope's block is its count alone (`skip_held`).
        if !env.skip_held(BLOCK_SIZE as u32) {
            let mut run = env.run();
            for _ in 0..BLOCK_SIZE {
                run.step(env);
            }
            env.store(run);
        }
        // A ramp's block: Σ (inc + s·dinc) for s < 64 (private #164); 0 adds 0.
        let ramp = dinc.wrapping_mul((BLOCK_SIZE * (BLOCK_SIZE - 1) / 2) as i32);
        self.phase[op] = self.phase[op]
            .wrapping_add(o.inc.wrapping_mul(BLOCK_SIZE as u32))
            .wrapping_add_signed(ramp);
        self.out[op] = 0.0;
        self.hist[op] = 0.0;
    }

    #[inline(always)]
    fn keep(&mut self, op: usize, st: &OpState) {
        self.phase[op] = st.phase;
        self.out[op] = st.prev;
        self.hist[op] = st.hist;
    }

    fn render_samples(
        &mut self,
        blk: &KernelBlock,
        dinc: &[i32; OPS],
        env: &mut [OpEnv; OPS],
        out: &mut [f32; BLOCK_SIZE],
        taps: &mut TapRows,
    ) {
        let plan = blk.plan;
        let dm = (blk.morph_to - blk.morph_from) * STEP;
        let mut w = [0.0f32; MAX_EDGES];
        let mut dw = [0.0f32; MAX_EDGES];
        let mut src = [0u8; MAX_EDGES];
        for e in 0..plan.edge_count() {
            let edge = plan.edges[e];
            w[e] = blend(edge.a, edge.b, blk.morph_from) * PM_SCALE;
            dw[e] = (edge.b - edge.a) * dm * PM_SCALE;
            src[e] = edge.src;
        }
        let mut lanes: [Lane; OPS] = core::array::from_fn(|k| {
            let op = plan.order[k] as usize % OPS;
            let o = &blk.ops[op];
            let (src, feedback) = match &o.kind {
                &KindBlock::Table {
                    lo,
                    hi,
                    xfade_from,
                    xfade_to,
                } => (
                    Src::Table {
                        xfade: xfade_from,
                        dxfade: (xfade_to - xfade_from) * STEP,
                        lo,
                        hi,
                    },
                    o.feedback * 0.5 * PHASE_UNITS,
                ),
                KindBlock::Noise(nb) => (
                    Src::Noise(Noise::new(self.rng[op], self.state[op].poles(), nb)),
                    0.0,
                ),
                KindBlock::Formant(fb) => (
                    Src::Formant(
                        Grains::new(self.state[op].grains(), fb),
                        FormantRamps::new(fb),
                    ),
                    0.0,
                ),
            };
            Lane {
                op,
                phase: self.phase[op],
                inc: o.inc,
                dinc: dinc[op],
                gain: o.gain_from,
                dgain: (o.gain_to - o.gain_from) * STEP,
                carrier: blend(plan.carrier_a[op], plan.carrier_b[op], blk.morph_from),
                dcarrier: (plan.carrier_b[op] - plan.carrier_a[op]) * dm,
                feedback,
                hist: self.hist[op],
                src,
                edges: (plan.starts[k] as usize, plan.starts[k + 1] as usize),
                env: env[op],
            }
        });
        // Silent lanes are skipped, as in `render_ops` and `AlgoEngine::cost`.
        // Only on the first sample does a silent operator's last output still
        // reach the lanes before it; from its turn on it reads 0.
        let mut live = [0usize; OPS];
        let mut n = 0;
        for (k, l) in lanes.iter().enumerate() {
            if !silent(&blk.ops[l.op]) {
                live[n] = k;
                n += 1;
            }
        }
        let mut norm = blk.norm_from;
        let dnorm = (blk.norm_to - blk.norm_from) * STEP;
        let (first, rest) = out.split_at_mut(1);
        let mut acc = 0.0f32;
        for l in lanes.iter_mut() {
            if silent(&blk.ops[l.op]) {
                self.out[l.op & 7] = 0.0;
            } else {
                acc += self.step(l, &mut w, &dw, &src);
            }
        }
        first[0] = acc * norm;
        norm += dnorm;
        self.tap(taps, 0);
        for (i, s) in rest.iter_mut().enumerate() {
            let mut acc = 0.0f32;
            for &k in &live[..n] {
                acc += self.step(&mut lanes[k], &mut w, &dw, &src);
            }
            *s = acc * norm;
            norm += dnorm;
            self.tap(taps, i + 1);
        }
        for l in &lanes {
            if silent(&blk.ops[l.op]) {
                self.idle(&blk.ops[l.op], dinc[l.op], l.op, &mut env[l.op]);
            } else {
                self.phase[l.op] = l.phase;
                self.hist[l.op] = l.hist;
                env[l.op] = l.env;
                match &l.src {
                    Src::Noise(n) => self.keep_poles(l.op, n),
                    Src::Formant(g, _) => self.keep_grains(l.op, g),
                    Src::Table { .. } => {}
                }
            }
        }
    }

    /// Sample `s` of each wanted tap: its op's latest output (0 if silent).
    #[inline(always)]
    fn tap(&self, taps: &mut TapRows, s: usize) {
        for (op, row) in TapOp::ALL.iter().zip(taps.rows_mut()) {
            if let Some(row) = row {
                row[s] = tap_sample(self.out[op.op_index()]);
            }
        }
    }

    /// One sample of one lane; returns its carrier share.
    #[inline(always)]
    fn step(
        &mut self,
        l: &mut Lane,
        w: &mut [f32; MAX_EDGES],
        dw: &[f32; MAX_EDGES],
        src: &[u8; MAX_EDGES],
    ) -> f32 {
        let prev = self.out[l.op & 7];
        let mut pm = l.feedback * (prev + l.hist);
        for e in l.edges.0..l.edges.1.min(MAX_EDGES) {
            pm += w[e] * self.out[src[e] as usize & 7];
            w[e] += dw[e];
        }
        let (ph, wrapped) = l.phase.overflowing_add(l.inc);
        l.phase = ph;
        l.inc = l.inc.wrapping_add_signed(l.dinc);
        let pm_phase = (pm as i32 as u32) << 8;
        let p = ph.wrapping_add(pm_phase);
        let (y, weight) = match &mut l.src {
            Src::Table {
                xfade,
                dxfade,
                lo,
                hi,
            } => {
                let y = read(lo, hi, *xfade, p) * l.env.step() * l.gain;
                *xfade += *dxfade;
                (y, l.carrier)
            }
            Src::Noise(n) => (n.tone(p) * l.env.step() * l.gain, l.carrier),
            // `pm` is the links' alone: the lane's feedback is 0.
            Src::Formant(g, r) => {
                let pm = g.links(pm);
                let pm_c = pm + r.feedback() * (prev + l.hist);
                let y = g.tick_at(ph, wrapped, pm, (pm_c as i32 as u32) << 8)
                    * l.env.step()
                    * l.gain
                    * r.gm();
                (y, r.weight(l.carrier))
            }
        };
        l.gain += l.dgain;
        l.hist = prev;
        self.out[l.op & 7] = y;
        let c = weight * y;
        l.carrier += l.dcarrier;
        c
    }
}

const STEP: f32 = 1.0 / BLOCK_SIZE as f32;

/// No operator's increment ramps (`render`).
const STEADY: [i32; OPS] = [0; OPS];

/// Whether `blk` gains from `render_ops::<true>`: on the M7 its no-PM
/// loop saves five instructions a sample on each lit table op with no link
/// and FEEDBACK 0, and costs every other loop one. Only picks the copy:
/// either renders any block bit for bit.
fn skip_pm_gains(blk: &KernelBlock) -> bool {
    let plan = blk.plan;
    let (mut free, mut other) = (0u32, 0u32);
    for k in 0..OPS {
        let o = &blk.ops[plan.order[k] as usize % OPS];
        if silent(o) {
            continue;
        }
        if is_table(o)
            && o.feedback * 0.5 * PHASE_UNITS == 0.0
            && plan.starts[k + 1] <= plan.starts[k]
        {
            free += 1;
        } else {
            other += 1;
        }
    }
    5 * free > other
}

/// An operator's block in `render_ops`, written before it is read.
type Row = [MaybeUninit<f32>; BLOCK_SIZE];

/// `rows` as the samples they hold.
///
/// # Safety
/// Every sample of `rows` is written.
#[inline(always)]
unsafe fn written(rows: &[Row]) -> &[[f32; BLOCK_SIZE]] {
    // SAFETY: `MaybeUninit<f32>` has `f32`'s layout, so a `Row` has
    // `[f32; BLOCK_SIZE]`'s, and the caller vouches each sample is written.
    unsafe { &*(rows as *const [Row] as *const [[f32; BLOCK_SIZE]]) }
}

/// `row` zeroed, as samples: a noise or formant op's, which its run may
/// leave in part.
#[inline(always)]
fn zeroed(row: &mut Row) -> &mut [f32; BLOCK_SIZE] {
    *row = [MaybeUninit::new(0.0); BLOCK_SIZE];
    // SAFETY: every sample was just written; `MaybeUninit<f32>` has
    // `f32`'s layout.
    unsafe { &mut *(row as *mut Row as *mut [f32; BLOCK_SIZE]) }
}

/// A block of no PM: what an operator with no links reads (and doesn't).
static ZEROS: [f32; BLOCK_SIZE] = [0.0; BLOCK_SIZE];

/// The links' PM, summed in the order `tick` adds them, from 0.0: the
/// first link's term is its sum's start, so no row is cleared first.
#[inline(never)]
fn link_sum(links: &[Option<Link>; 5]) -> [f32; BLOCK_SIZE] {
    let mut ls = links.iter().flatten().copied();
    let Some(mut l) = ls.next() else {
        return ZEROS;
    };
    let mut pm: [f32; BLOCK_SIZE] = core::array::from_fn(|s| {
        let p = 0.0 + l.w * l.src[s];
        l.w += l.dw;
        p
    });
    for mut l in ls {
        for (p, &x) in pm.iter_mut().zip(l.src) {
            *p += l.w * x;
            l.w += l.dw;
        }
    }
    pm
}

/// A tap row's sample: the op's output held to ±1 (a NaN to −1, as
/// `clampf`), by compare and select: `max`/`min` on a value read back from
/// memory cost twice the instructions.
#[inline(always)]
fn tap_sample(y: f32) -> f32 {
    let y = if y >= -1.0 { y } else { -1.0 };
    if y <= 1.0 { y } else { 1.0 }
}

/// A noise operator's generator, poles and ramps (spec § 4). The input
/// gain ramps as `g = c·k`, the first pole's real gain: ramping `k` alone
/// would scale wide noise by a narrow band's `k` mid-ramp, a burst the
/// poles then hold (+9 dB over 10 ms, 4 kHz to 20 Hz).
#[derive(Clone, Copy)]
struct Noise {
    rng: u32,
    y1: f32,
    y2: f32,
    c: f32,
    dc: f32,
    g: f32,
    dg: f32,
    alpha: f32,
    dalpha: f32,
    beta: f32,
    dbeta: f32,
    sine: &'static Table,
}

#[derive(Clone, Copy)]
struct NoiseState {
    phase: u32,
    inc: u32,
    gain: f32,
    dgain: f32,
    carrier: f32,
    dcarrier: f32,
    prev: f32,
    hist: f32,
    n: Noise,
}

/// A formant operator's lanes running one block: its latched state, the
/// block's law for grains that start in it, and the PM share's ramp.
#[derive(Clone, Copy)]
struct Grains<'a> {
    st: FormantState,
    b: &'a FormantBlock,
    pm_k: f32,
    dpm_k: f32,
    sine: &'static Table,
    #[cfg(any(test, feature = "test-support"))]
    cuts: u32,
}

/// What a formant operator's samples carry from one to the next: its
/// gain, carrier weight, last two outputs and ramps, all scalars.
#[derive(Clone, Copy)]
struct Carry {
    gain: f32,
    dgain: f32,
    carrier: f32,
    dcarrier: f32,
    prev: f32,
    hist: f32,
    r: FormantRamps,
}

/// A formant operator's block state: its clock, carry and lanes, worked
/// in place (by `&mut`, never copied whole: it is 160 bytes).
struct FormantLane<'a> {
    phase: u32,
    inc: u32,
    c: Carry,
    g: Grains<'a>,
}

#[derive(Clone, Copy)]
struct OpState {
    phase: u32,
    inc: u32,
    /// The increment's step a sample (`render_ramped`), 0 held.
    dinc: i32,
    gain: f32,
    dgain: f32,
    carrier: f32,
    dcarrier: f32,
    feedback: f32,
    prev: f32,
    hist: f32,
    xfade: f32,
    dxfade: f32,
    lo: &'static Table,
    hi: &'static Table,
}

#[derive(Clone, Copy)]
struct Link<'a> {
    w: f32,
    dw: f32,
    src: &'a [f32; BLOCK_SIZE],
}
