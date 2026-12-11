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
use crate::ui::op_page::Inset;

/// `Inset::look`'s answer.
pub(super) fn band(algo: &AlgoParams, live: &FormantView, op: Op) -> (EnvRates, Inset, u32) {
    let rates = algo.ops[op.index()].rates();
    let inset = inset(algo, live, op);
    (rates, inset, key(rates, inset))
}

/// Operator `op` of `algo`'s inset, `live` the edited Part's newest
/// voice: a formant's grain at the SKIRT the voice latched at its note-on
/// while it sounds, else the stored one (private #493).
pub fn inset(algo: &AlgoParams, live: &FormantView, op: Op) -> Inset {
    let i = op.index();
    let at = |v: &FormantView| (v.fc[i], v.bw_eff[i], v.skirt.get(i));
    let (fc, bw, skirt) = if live.takes(i) {
        at(live)
    } else {
        at(&FormantView::resting(algo))
    };
    match algo.kinds().get(i) {
        OpKind::Table(w) => Inset::Wave(w),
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
pub fn key(r: EnvRates, inset: Inset) -> u32 {
    let rates = u32::from(r.ar) << 18
        | u32::from(r.d1r) << 13
        | u32::from(r.d2r) << 8
        | u32::from(r.d1l) << 4
        | u32::from(r.rr);
    let hz = |x: f32| libm::roundf(x) as u32;
    let (code, drawn) = match inset {
        Inset::Wave(w) => (w.get(), [0; 3]),
        Inset::Grain { skirt, fc, bw } => (OpKind::Formant.code(), [hz(fc), hz(bw), skirt as u32]),
        Inset::Band { fc, bw } => (OpKind::Noise.code(), [hz(fc), hz(bw), 0]),
    };
    crate::ui::region::fold_keys((u32::from(code) << 23 | rates).into(), &drawn)
}
