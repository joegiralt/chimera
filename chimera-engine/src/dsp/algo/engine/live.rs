// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::math::clampf;

use super::{AlgoLive, FormantView, OpLatch, Skirts};
use crate::addr::{BlockRef, Op, ParamAddr};
use crate::dsp::algo::formant::{Skirt, formant_law};
use crate::dsp::algo::kinds::OpKind;
use crate::dsp::algo::params::{AlgoOpParams, AlgoParams, bw_hz};
use crate::dsp::algo::plan::OPS;
use crate::dsp::algo::tx::{detune_at, ratio_at};
use crate::dsp::algo::vowel::{VowelSlot, fc_hz, resolve_slots};

impl FormantView {
    pub const NONE: FormantView = FormantView {
        fc: [0.0; OPS],
        bw_eff: [0.0; OPS],
        skirt: Skirts::S0,
        sounding: false,
        tones: 0,
    };

    /// A voice's view, sounding: `(fc, bw_eff)` and SKIRT per operator.
    pub fn live(bands: [(f32, f32); OPS], skirt: [Skirt; OPS]) -> FormantView {
        FormantView {
            fc: bands.map(|band| band.0),
            bw_eff: bands.map(|band| band.1),
            skirt: Skirts::of(skirt),
            sounding: true,
            tones: 0,
        }
    }

    /// Operator `op`'s band is the live voice's: one sounds and has
    /// taken the operator's law.
    pub fn takes(&self, op: Op) -> bool {
        self.sounding && self.fc.get(op.index()).is_some_and(|&fc| fc > 0.0)
    }

    /// `p` with no voice (spec § 6): each operator's FC and BW_eff at C4,
    /// VOWEL and its slot as stored; at C4 KEY moves nothing.
    pub fn resting(p: &AlgoParams) -> FormantView {
        const C4_HZ: f32 = 261.625_58;
        let vslot = core::array::from_fn(|i| {
            VowelSlot::from_code(p.ops[i].vslot).unwrap_or(VowelSlot::Off)
        });
        let slots = resolve_slots(&p.kinds(), vslot);
        let vowel = f32::from(p.vowel);
        let mut v = FormantView::NONE;
        v.skirt = Skirts::of(p.ops.map(|op| Skirt::from_code(op.skirt)));
        for (i, o) in p.ops.iter().enumerate() {
            let fc = fc_hz(f32::from(o.frmt), vowel, slots[i], 0.0, 0.0);
            let bw = bw_hz(f32::from(o.bw));
            (v.fc[i], v.bw_eff[i]) = match p.kinds().get(i) {
                OpKind::Formant => {
                    let f0 = C4_HZ
                        * ratio_at(o.coarse, f32::from(o.fine))
                        * detune_at(f32::from(o.detune));
                    let law = formant_law(f0, fc, bw, Skirt::from_code(o.skirt));
                    (law.fc, law.bw_eff)
                }
                OpKind::Noise => (fc, bw),
                OpKind::Table(_) => (0.0, 0.0),
            };
        }
        v
    }
}

impl AlgoLive {
    pub fn from_params(p: &AlgoParams) -> Self {
        let op = |f: fn(&AlgoOpParams) -> f32| core::array::from_fn(|i| f(&p.ops[i]));
        let level = op(|o| f32::from(o.level));
        Self {
            morph: f32::from(p.morph),
            level,
            patch: level,
            fine: op(|o| f32::from(o.fine)),
            detune: op(|o| f32::from(o.detune)),
            feedback: op(|o| o.feedback.steps()),
            velocity: op(|o| f32::from(o.velocity)),
            frmt: op(|o| f32::from(o.frmt)),
            bw: op(|o| f32::from(o.bw)),
            vowel: f32::from(p.vowel),
            routed: [false; OPS],
            morph_routed: false,
        }
    }

    /// The slot that plays `addr`, if it is one of these.
    fn slot(&mut self, addr: ParamAddr) -> Option<&mut f32> {
        Some(match (addr.block, addr.param) {
            (BlockRef::Algo, AlgoParams::MORPH) => &mut self.morph,
            (BlockRef::Algo, AlgoParams::VOWEL) => &mut self.vowel,
            (BlockRef::AlgoOp(op), id) => {
                let i = op.index();
                match id {
                    AlgoOpParams::LEVEL => &mut self.level[i],
                    AlgoOpParams::FINE => &mut self.fine[i],
                    AlgoOpParams::DETUNE => &mut self.detune[i],
                    AlgoOpParams::FEEDBACK => &mut self.feedback[i],
                    AlgoOpParams::VELOCITY => &mut self.velocity[i],
                    AlgoOpParams::FRMT => &mut self.frmt[i],
                    AlgoOpParams::BW => &mut self.bw[i],
                    _ => return None,
                }
            }
            _ => return None,
        })
    }

    /// Plays `v` for `addr`, a knob on its way (`false` for any other
    /// address, which the voice writes to its blocks).
    pub fn set(&mut self, addr: ParamAddr, v: f32) -> bool {
        if let (BlockRef::AlgoOp(op), AlgoOpParams::LEVEL) = (addr.block, addr.param) {
            self.patch[op.index()] = v;
        }
        self.slot(addr).map(|s| *s = v).is_some()
    }

    /// What it plays for `addr`, if it is one of these.
    pub fn get(&self, addr: ParamAddr) -> Option<f32> {
        let mut c = *self;
        c.slot(addr).map(|s| *s)
    }

    /// Takes a mod offset aimed at one of these: MORPH, VOWEL, a LEVEL,
    /// FRMT or BW, the modulatable ones (`false` for any other destination,
    /// which the voice applies to its blocks as before).
    pub fn offset(&mut self, addr: ParamAddr, off: f32) -> bool {
        let Some(slot) = self.slot(addr) else {
            return false;
        };
        if let Some(s) = addr.spec() {
            *slot = clampf(*slot + off * (s.max - s.min), s.min, s.max);
        }
        true
    }
}

impl OpLatch {
    pub(super) const INIT: OpLatch = OpLatch {
        skirt: Skirt::S1,
        slot: None,
        key: 0.0,
        mix: (1.0, 0.0),
    };
}
