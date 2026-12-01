// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::clampf;

use chimera_hal::BLOCK_SIZE;

use super::{AudioShared, DacBlocks};
use crate::comp_key::Pairs;
use crate::dsp::ease::{Ease, GATE_BLOCKS, ease_coeff, step_of};
use crate::dsp::fx_bus::awake::{Fx, FxSet, Wake, WakeStep};
use crate::dsp::fx_bus::{FX_SENDS, FxBus};
use crate::dsp::rev::sync::Tempo;
use crate::dsp::{Gain, Stereo};
use crate::hw::{DAC_PAIRS, MAX_PARTS};
use crate::part::DacPair;
use crate::project::{PartId, PartSet};

/// Constant-power pan: (left, right) gains for `pan` in -1..1. Centre is
/// -3 dB per side; hard left/right is unity on one side, exactly 0 on the
/// other. Out-of-range `pan` is clamped (NaN reads as centre).
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let pan = if pan.is_nan() {
        0.0
    } else {
        clampf(pan, -1.0, 1.0)
    };
    let q = core::f32::consts::FRAC_PI_4;
    (libm::sinf((1.0 - pan) * q), libm::sinf((1.0 + pan) * q))
}

/// Each Part's last pan and its `pan_gains`, and its mix gains eased
/// (never snap). `pan_gains` is two libm `sinf`, f64 inside, and was
/// most of what mixing cost, so the audio thread pays it only when a pan
/// moves.
#[derive(Clone, Copy, Debug, Default)]
pub struct MixState {
    pans: [Option<(u32, (f32, f32))>; MAX_PARTS],
    /// L and R (pan × LEVEL) and the three sends, per Part.
    gains: [[Ease; MIX_GAINS]; MAX_PARTS],
    /// Each Part's DAC pair, crossfaded when OUT moves it.
    routes: [Option<Route>; MAX_PARTS],
    /// The sends, and those held shut while an effect's room is made (ADR
    /// 0361).
    pub(super) wake: Wake,
}

/// A Part's DAC pair. An OUT moved while the Part sounds crossfades from
/// the pair it leaves over `GATE_BLOCKS` (20 ms), linearly, as the stage
/// gates do, never a cut (private #250). A move back mid-fade carries on from
/// where the fade is; a move to a third pair waits for the fade to land,
/// then fades on, so the pair it leaves is never cut either. `None` in
/// `MixState` is unprimed: the first block lands.
#[derive(Clone, Copy, Debug)]
pub(super) struct Route {
    now: DacPair,
    was: DacPair,
    /// Blocks of the crossfade still to run.
    left: u8,
}

impl Route {
    /// Landed on `to`.
    fn on(to: DacPair) -> Route {
        Route {
            now: to,
            was: to,
            left: 0,
        }
    }

    /// The pairs this block feeds, each with its share's `(from, to)`:
    /// `now`'s, whole, or while a move fades `now`'s rising and the left
    /// pair's falling. A Part not sounding lands.
    #[inline]
    fn step(r: &mut Option<Route>, to: DacPair, sounding: bool) -> [(usize, (f32, f32)); 2] {
        if !sounding {
            *r = None;
        }
        let r = r.get_or_insert_with(|| Route::on(to));
        if to != r.now {
            if r.left == 0 {
                (r.was, r.now, r.left) = (r.now, to, GATE_BLOCKS);
            } else if to == r.was {
                (r.was, r.now, r.left) = (r.now, to, GATE_BLOCKS - r.left);
            }
        }
        let share = |n: u8| f32::from(GATE_BLOCKS - n) / f32::from(GATE_BLOCKS);
        let from = share(r.left);
        r.left = r.left.saturating_sub(1);
        let to = share(r.left);
        [
            (r.now.index(), (from, to)),
            (r.was.index(), (1.0 - from, 1.0 - to)),
        ]
    }
}

/// A Part's eased gains: L, R and, from `SEND_GAINS`, the three sends.
pub(super) const MIX_GAINS: usize = SEND_GAINS + FX_SENDS;
const SEND_GAINS: usize = 2;

impl MixState {
    /// The effects `parts`' sends still feed: their eases are up.
    #[inline]
    pub(super) fn sends_up(&self, parts: PartSet) -> FxSet {
        let easing = PartId::ALL.into_iter().zip(&self.gains);
        let easing = easing.filter(|(id, _)| parts.contains(*id));
        easing.fold(FxSet::EMPTY, |up, (_, gains)| {
            let eases = gains[SEND_GAINS..].iter().zip(Fx::ALL);
            eases.fold(up, |up, (ease, fx)| up.with_if(fx, ease.at() != 0.0))
        })
    }

    /// The sends of a held or opened effect are at 0: an opened one's ease
    /// in from there.
    #[inline]
    pub(super) fn restart_sends(&mut self, step: WakeStep) {
        let shut = step.held.or(step.opened);
        for gains in &mut self.gains {
            for (ease, fx) in gains[SEND_GAINS..].iter_mut().zip(Fx::ALL) {
                if shut.contains(fx) {
                    ease.land(0.0);
                }
            }
        }
    }

    fn pan_gains(&mut self, p: usize, pan: f32) -> (f32, f32) {
        match self.pans[p] {
            Some((bits, g)) if bits == pan.to_bits() => g,
            _ => {
                let g = pan_gains(pan);
                self.pans[p] = Some((pan.to_bits(), g));
                g
            }
        }
    }
}

/// Adds a moving gain's ramp past its start to side `SIDE` of `out`
/// (`S` sides, interleaved): `bus · step·(i + 1)`. The mix passes play
/// each gain at its block's start; only the gains that move pay for this.
#[inline(always)]
pub(super) fn glide<const S: usize, const SIDE: usize>(
    bus: &[f32; BLOCK_SIZE],
    step: f32,
    out: &mut [f32],
) {
    // `n` counts in whole floats, exactly `(i + 1) as f32`.
    let mut n = 0.0f32;
    for (o, &b) in out.as_chunks_mut::<S>().0.iter_mut().zip(bus) {
        n += 1.0;
        o[SIDE] += b * (step * n);
    }
}

/// Samples per step of the send and the pair passes, sized so their
/// accumulators stay in the FPU's 32 registers once LLVM unrolls the Parts
/// by four (at 4 the send pass spills).
pub(super) const SEND_STEP: usize = 2;
pub(super) const PAIR_STEP: usize = 8;
const _: () = assert!(BLOCK_SIZE.is_multiple_of(SEND_STEP) && BLOCK_SIZE.is_multiple_of(PAIR_STEP));

/// Steps 2–4 of `render`: each written Part's bus, panned and levelled,
/// into its pair and, by its sends, into the FX sends, each gain eased
/// (`MixState`); then the FX bus
/// once, its return on pair 1; then the master section (`FxBus::master`);
/// then the output stage (`FxBus::limit`, ADR 0050), which trims and
/// limits the block before this one.
/// Returns the scope block (the written buses summed). Separate so the
/// bench can time it without voices.
///
/// Each output sample is summed in registers from 0.0, Part by Part in
/// order (the return last), and stored once: the same additions in the
/// same order as adding each Part into zeroed buffers, a fraction of the
/// loads and stores.
#[expect(
    clippy::too_many_arguments,
    reason = "the block kernel's inputs, read where they live: bundling them would only be unpacked here"
)]
pub fn mix_parts(
    buses: &[[f32; BLOCK_SIZE]; MAX_PARTS],
    written: &[bool; MAX_PARTS],
    sends: &mut [[f32; BLOCK_SIZE]; FX_SENDS],
    mix: &mut MixState,
    fx: &mut FxBus,
    shared: &AudioShared,
    tempo: Tempo,
    sample_rate: u32,
    dac: &mut DacBlocks,
) -> [f32; BLOCK_SIZE] {
    let none: Sides = [None; MAX_PARTS];
    mix_sided(
        (buses, &none),
        written,
        sends,
        mix,
        (fx, None),
        shared,
        tempo,
        sample_rate,
        dac,
    )
}

/// Each Part's side, beside its mono bus (the mid), where a DRUM pad's
/// PAN put one this block (`MidSide`): its pairs' left takes mid − side,
/// right mid + side. The sends and the scope take the mid.
pub type Sides = [Option<[f32; BLOCK_SIZE]>; MAX_PARTS];

/// `mix_parts` with each Part's side (`Sides`); a Part without one mixes
/// bit for bit as `mix_parts` does.
#[expect(
    clippy::too_many_arguments,
    reason = "the block kernel's inputs, read where they live: bundling them would only be unpacked here"
)]
pub(super) fn mix_sided(
    (buses, sides): (&[[f32; BLOCK_SIZE]; MAX_PARTS], &Sides),
    written: &[bool; MAX_PARTS],
    sends: &mut [[f32; BLOCK_SIZE]; FX_SENDS],
    mix: &mut MixState,
    (fx, eqs): (&mut FxBus, Option<&mut crate::part_eq::PartEqs>),
    shared: &AudioShared,
    tempo: Tempo,
    sample_rate: u32,
    dac: &mut DacBlocks,
) -> [f32; BLOCK_SIZE] {
    // The written Parts in order, gains hoisted at their block's start; by
    // pair for the dry mix. The Parts whose gains move, with their pair and
    // steps.
    let mut src = [(&buses[0], [0.0f32; FX_SENDS]); MAX_PARTS];
    let mut n = 0;
    let mut dry = [[(&buses[0], 0.0f32, 0.0f32); MAX_PARTS]; DAC_PAIRS];
    let mut dry_n = [0usize; DAC_PAIRS];
    // Two a Part while OUT's move crossfades it.
    let mut moving = [(&buses[0], 0usize, [0.0f32; MIX_GAINS]); 2 * MAX_PARTS];
    let mut moving_n = 0;
    // The sided Parts, by pair: the side, its gains, their steps.
    let mut sided = [[(&buses[0], [0.0f32; 4]); MAX_PARTS]; DAC_PAIRS];
    let mut sided_n = [0usize; DAC_PAIRS];
    let k = ease_coeff(sample_rate);
    let mut shares = [None; MAX_PARTS];
    for (p, part) in shared.parts.iter().enumerate() {
        let (gl, gr) = mix.pan_gains(p, part.mix.pan);
        // Expression swells the whole Part, its FX feed too (ADR 0263):
        // 1.0, every gain bit for bit, at 127.
        let x = Gain::new(crate::part::expressed(1.0, part.expression));
        let [s0, s1, s2] = part.params.out.sends.map(|s| s.gain().times(x));
        let level = Gain::new(part.mix.level).times(x);
        let to: [Gain; MIX_GAINS] = [
            Gain::new(gl).times(level),
            Gain::new(gr).times(level),
            s0,
            s1,
            s2,
        ];
        let route = Route::step(&mut mix.routes[p], part.mix.output, written[p]);
        let eases = &mut mix.gains[p];
        // A part with no voices this block has a silent bus: nothing to
        // add, and its gains land unheard.
        if !written[p] {
            for (e, t) in eases.iter_mut().zip(to) {
                e.land(t.get());
            }
            continue;
        }
        let g: [(f32, f32); MIX_GAINS] = core::array::from_fn(|j| eases[j].step(to[j].get(), k));
        // The Part's share of its pair, as the passes below play it: what
        // KEY's PART n puts back (ADR 0303).
        shares[p] = Some(crate::comp_key::PartShare {
            left: g[0],
            right: g[1],
        });
        let bus = &buses[p];
        src[n] = (bus, [g[2].0, g[3].0, g[4].0]);
        n += 1;
        // Its pair, and while OUT's move fades the pair it leaves: L and R
        // at each one's share, the sends with the first alone.
        for (i, &(k, (a, b))) in route.iter().enumerate() {
            if i == 1 && a == 0.0 && b == 0.0 {
                break;
            }
            let lr = |(x, y): (f32, f32)| (x * a, y * b);
            let (l, r) = (lr(g[0]), lr(g[1]));
            dry[k][dry_n[k]] = (bus, l.0, r.0);
            dry_n[k] += 1;
            let mut steps = g.map(|g| step_of(g, BLOCK_SIZE));
            (steps[0], steps[1]) = (step_of(l, BLOCK_SIZE), step_of(r, BLOCK_SIZE));
            if i == 1 {
                steps[2..].fill(0.0);
            }
            if steps.iter().any(|&s| s != 0.0) {
                moving[moving_n] = (bus, k, steps);
                moving_n += 1;
            }
            if let Some(side) = &sides[p] {
                sided[k][sided_n[k]] = (side, [l.0, r.0, steps[0], steps[1]]);
                sided_n[k] += 1;
            }
        }
    }
    let moving = &moving[..moving_n];

    let mut scope = [0.0f32; BLOCK_SIZE];
    // No Part written: every sum is its +0 start, as the scope's is (private #793).
    if n == 0 && crate::dsp::may_skip() {
        *sends = [[0.0; BLOCK_SIZE]; FX_SENDS];
    } else {
        let [s0, s1, s2] = &mut *sends;
        for c in 0..BLOCK_SIZE / SEND_STEP {
            let i = c * SEND_STEP;
            let mut a = [[0.0f32; SEND_STEP]; FX_SENDS + 1];
            for &(bus, amt) in &src[..n] {
                for k in 0..SEND_STEP {
                    let b = bus[i + k];
                    a[0][k] += b * amt[0];
                    a[1][k] += b * amt[1];
                    a[2][k] += b * amt[2];
                    a[3][k] += b;
                }
            }
            s0[i..i + SEND_STEP].copy_from_slice(&a[0]);
            s1[i..i + SEND_STEP].copy_from_slice(&a[1]);
            s2[i..i + SEND_STEP].copy_from_slice(&a[2]);
            scope[i..i + SEND_STEP].copy_from_slice(&a[3]);
        }
    }
    for &(bus, _, steps) in moving {
        for (send, &step) in sends.iter_mut().zip(&steps[2..]) {
            if step != 0.0 {
                glide::<1, 0>(bus, step, send);
            }
        }
    }

    // The FX bus once; its return lands on pair 1, L and R.
    let mut ret = Stereo::SILENT;
    fx.process_washed(sends, &shared.fx, tempo, sample_rate, &mut ret, eqs);

    let (out, zero) = dac.mix_known();
    for (k, pair) in out.iter_mut().enumerate() {
        let parts = &dry[k][..dry_n[k]];
        // Nothing routed (pair 1 takes the FX return): +0s, already there
        // if this block's pair was +0 when it went out (private #793).
        if k != 0 && parts.is_empty() {
            if zero[k] && crate::dsp::may_skip() {
                crate::dsp::skipped(crate::dsp::Skip::Pairs);
            } else {
                pair.fill(0.0);
                zero[k] = true;
            }
            continue;
        }
        zero[k] = false;
        for c in 0..BLOCK_SIZE / PAIR_STEP {
            let i = c * PAIR_STEP;
            let mut a = [0.0f32; 2 * PAIR_STEP];
            for &(bus, gl, gr) in parts {
                for j in 0..PAIR_STEP {
                    a[2 * j] += bus[i + j] * gl;
                    a[2 * j + 1] += bus[i + j] * gr;
                }
            }
            if k == 0 {
                for j in 0..PAIR_STEP {
                    a[2 * j] += ret.l[i + j];
                    a[2 * j + 1] += ret.r[i + j];
                }
            }
            pair[2 * i..2 * (i + PAIR_STEP)].copy_from_slice(&a);
        }
    }
    for &(bus, k, [l, r, ..]) in moving {
        if l != 0.0 {
            glide::<2, 0>(bus, l, &mut out[k]);
        }
        if r != 0.0 {
            glide::<2, 1>(bus, r, &mut out[k]);
        }
    }
    // The sides, after: left takes − side, right + side, each at its
    // gain's ramp.
    for (k, (row, n)) in sided.iter().zip(sided_n).enumerate() {
        for &(side, [gl, gr, l, r]) in &row[..n] {
            let mut t = 0.0f32;
            for (o, &x) in out[k].as_chunks_mut::<2>().0.iter_mut().zip(side) {
                t += 1.0;
                o[0] -= x * (gl + l * t);
                o[1] += x * (gr + r * t);
            }
        }
    }
    // The master section, after every pair is summed; then the output stage.
    let tap = crate::comp_key::Tap {
        buses,
        sides,
        shares: &shares,
        parts: &shared.parts,
    };
    if fx.master_keyed(out, &shared.fx, sample_rate, Some(&tap)) == Pairs::Scaled {
        // Scaled: its +0 pairs no longer known.
        *zero = [false; DAC_PAIRS];
    }
    fx.limit(dac, &shared.fx, sample_rate);
    scope
}
