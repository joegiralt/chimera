// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! An OP page's band (ADR 0130): its operator's envelope, its kind's
//! inset and the key its redraw follows. Bank 2's, beside the operator
//! cells' words; bank 1 asks through `Inset::look`.

use crate::addr::Op;
use crate::dsp::algo::engine::FormantView;
use crate::dsp::algo::env::EnvRates;
use crate::dsp::algo::kinds::OpKind;
use crate::dsp::algo::params::AlgoParams;
use crate::dsp::algo::plan::OPS;
use crate::ui::op_page::Inset;

/// `Inset::look`'s answer.
pub(super) fn band(
    algo: &AlgoParams,
    live: &FormantView,
    op: Op,
) -> Option<(EnvRates, Inset, u32)> {
    let rates = algo.ops.get(op.index())?.rates();
    let inset = inset(algo, live, op);
    Some((rates, inset, key(rates, inset)))
}

/// Operator `op` of `algo`'s inset, `live` the edited Part's newest
/// voice: a formant's grain at the SKIRT the voice latched at its note-on
/// while it sounds, else the stored one (private #493).
pub fn inset(algo: &AlgoParams, live: &FormantView, op: Op) -> Inset {
    let index = op.index();
    let at = |view: &FormantView| {
        let hz = |a: &[f32; OPS]| a.get(index).copied().unwrap_or(0.0);
        (hz(&view.fc), hz(&view.bw_eff), view.skirt.get(index))
    };
    let (fc, bw, skirt) = if live.takes(index) {
        at(live)
    } else {
        at(&FormantView::resting(algo))
    };
    match algo.kinds().get(index) {
        OpKind::Table(wave) => Inset::Wave(wave),
        OpKind::Formant => Inset::Grain { skirt, fc, bw },
        OpKind::Noise => Inset::Band { fc, bw },
    }
}

/// What operator `op`'s band shows, `(fc, bw_eff)` Hz: the live voice's
/// while one sounds and has taken the operator's law, else the stored
/// params' at C4 (plan Ruling 8).
pub fn shown(algo: &AlgoParams, live: &FormantView, op: Op) -> (f32, f32) {
    match inset(algo, live, op) {
        Inset::Grain { fc, bw, .. } | Inset::Band { fc, bw } => (fc, bw),
        Inset::Wave(_) => (0.0, 0.0),
    }
}

/// What `draw_band` reads, for dirty tracking: AR D1R D2R 5 bits, D1L RR
/// 4 and the kind's code 5, exact, then a formant's or a band's drawn Hz
/// and SKIRT, each its own word: hashed whole (`fold_keys`), never XORed
/// over each other, so no change of one cancels a change of another.
pub fn key(env: EnvRates, inset: Inset) -> u32 {
    let rates = u32::from(env.ar) << 18_u32
        | u32::from(env.d1r) << 13_u32
        | u32::from(env.d2r) << 8_u32
        | u32::from(env.d1l) << 4_u32
        | u32::from(env.rr);
    // The Hz as drawn, rounded, by its bits.
    let hz = |x: f32| libm::roundf(x).to_bits();
    let (code, drawn) = match inset {
        Inset::Wave(wave) => (wave.get(), [0_u32; 3]),
        Inset::Grain { skirt, fc, bw } => (
            OpKind::Formant.code(),
            [hz(fc), hz(bw), u32::from(skirt.code())],
        ),
        Inset::Band { fc, bw } => (OpKind::Noise.code(), [hz(fc), hz(bw), 0_u32]),
    };
    crate::ui::region::fold_keys((u32::from(code) << 23_u32 | rates).into(), &drawn)
}
