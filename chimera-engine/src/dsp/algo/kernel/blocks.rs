// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::algo::formant::{PeakRamp, Skirt};
use crate::dsp::algo::plan::OPS;
use crate::dsp::algo::waves::{Table, WaveId};

#[derive(Clone, Copy, Debug)]
pub struct OpBlock {
    /// 2^32 is one cycle: the pitch, or a noise band's centre.
    pub inc: u32,
    /// `SAMPLE_SCALE` included on a table.
    pub gain_from: f32,
    pub gain_to: f32,
    /// `FEEDBACK_CYCLES` of the operator's setting; noise ignores it, and
    /// a formant ramps its own (`FormantBlock::feedback`).
    pub feedback: f32,
    pub kind: KindBlock,
}

/// What the operator plays this block, by kind.
#[derive(Clone, Copy, Debug)]
pub enum KindBlock {
    Table {
        lo: &'static Table,
        hi: &'static Table,
        /// The weight of `hi`, ramped across the block like the gain.
        xfade_from: f32,
        xfade_to: f32,
    },
    Noise(NoiseBlock),
    Formant(FormantBlock),
}

/// A formant operator's grain law this block (spec § 3). A grain that
/// starts in the block latches it; the clock is the operator's `inc`.
#[derive(Clone, Copy, Debug)]
pub struct FormantBlock {
    /// `1 / inc`.
    pub inv_inc: f32,
    /// FC per sample; FC < 24 kHz, so < 2^31.
    pub inc_c: u32,
    /// The window's length's reciprocal, 1/periods.
    pub inv_d: f32,
    /// Half the slack `2 − D` and the PM slope (`GrainPm`).
    pub h: f32,
    pub inv_h: f32,
    /// `delay_scale(h, FC/f0)`: the PM-moved carrier offset's scale.
    pub m: u32,
    /// The carrier's start at its grain's rest delay, so its zero sits at
    /// the window's centre: `cycles_to_phase(−FC/f0)` mid-slack (`h + D/2`
    /// is one period), and `cycles_to_phase(−D·FC/(2·f0))` for the reset
    /// grain (delay 0).
    pub c0: [u32; 2],
    /// `g_c / g_m`, ramped into the carrier weight.
    pub c_ratio: (f32, f32),
    /// The share of the links' PM taken, ramped: into both the grain delay
    /// and the carrier, so the delay law holds at the reduced depth.
    pub pm: (f32, f32),
    /// FDBK's cycles `(from, to)`, ramped into the carrier only.
    pub feedback: (f32, f32),
    /// The modulator gain `g_m` across the block, under the peak bound as
    /// the drive moves (`peak_ramp`).
    pub gm: PeakRamp,
    /// The latched SKIRT.
    pub skirt: Skirt,
}

/// A noise band's settings, each `(from, to)`, ramped across the block
/// (spec § 4): the poles' coefficient `c`, their input gain `k`, and the
/// noise and tone weights `alpha` and `beta`.
#[derive(Clone, Copy, Debug)]
pub struct NoiseBlock {
    pub c: (f32, f32),
    pub k: (f32, f32),
    pub alpha: (f32, f32),
    pub beta: (f32, f32),
}

pub(super) fn silent(o: &OpBlock) -> bool {
    o.gain_from == 0.0 && o.gain_to == 0.0
}

pub(super) fn is_table(o: &OpBlock) -> bool {
    matches!(o.kind, KindBlock::Table { .. })
}

/// A table operator's second table changes nothing this block: it is the
/// first (a sine's mips are one table), or its weight stays 0.
fn one_table(op: &OpBlock) -> bool {
    match &op.kind {
        KindBlock::Table {
            lo,
            hi,
            xfade_from,
            xfade_to,
        } => core::ptr::eq(*lo, *hi) || (*xfade_from == 0.0 && *xfade_to == 0.0),
        KindBlock::Noise(_) | KindBlock::Formant(_) => false,
    }
}

/// Every sounding table operator plays its first table alone
/// (`one_table`), and some does: `render_ops`' `ONE`. Only picks the copy,
/// as `skip_pm_gains`.
pub(super) fn reads_one(ops: &[OpBlock; OPS]) -> bool {
    let mut some = false;
    for op in ops {
        if silent(op) || !is_table(op) {
            continue;
        }
        if !one_table(op) {
            return false;
        }
        some = true;
    }
    some
}

/// A table operator's tables and crossfade; W1 for noise and formants,
/// which read their own lanes.
#[inline(always)]
pub(super) fn tables(o: &OpBlock) -> (&'static Table, &'static Table, f32, f32) {
    match o.kind {
        KindBlock::Table {
            lo,
            hi,
            xfade_from,
            xfade_to,
        } => (lo, hi, xfade_from, xfade_to),
        KindBlock::Noise(_) | KindBlock::Formant(_) => {
            let w = WaveId::W1.table(0);
            (w, w, 0.0, 0.0)
        }
    }
}
