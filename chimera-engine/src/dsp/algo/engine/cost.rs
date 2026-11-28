// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{AlgoEngine, DETUNE_TOP};
use crate::dsp::algo::algorithms::ALGORITHMS;
use crate::dsp::algo::kinds::OpKind;
use crate::dsp::algo::params::AlgoParams;
use crate::dsp::algo::plan::{MAX_EDGES, OPS};
use crate::dsp::algo::tx::ratio_at;
use crate::hw::{BLOCK_SIZE, Cost, SAMPLE_RATE};

impl AlgoEngine {
    /// Spans (fires) at grain clock `hz` in the worst block.
    pub fn spans(hz: f32) -> u32 {
        let per = (hz.max(0.0) * BLOCK_SIZE as f32 / SAMPLE_RATE as f32).min(BLOCK_SIZE as f32);
        let whole = per as u32;
        whole + u32::from(per > whole as f32) + 1
    }

    /// What a voice whose pitch can reach `top_hz` (note, TRNSP, bend,
    /// routes and a glide's start, before the operators' ratios) costs over
    /// the static terms: `SpanReach::of(..).extra(top_hz)`.
    pub fn high_note_extra(
        p: &AlgoParams,
        priced: &[bool; OPS],
        fine_top: &[bool; OPS],
        top_hz: f32,
    ) -> Cost {
        SpanReach::of(p, priced, fine_top).extra(top_hz)
    }

    /// A priced FRMT operator: its lanes (SKIRT 0's spans or moving loop
    /// cost less), with links or without, and its laws moving.
    pub const fn frmt_cost(skirt: u8, linked: bool) -> u32 {
        match (skirt == 0, linked) {
            (true, false) => Self::COST_FRMT_ONE.0 + Self::COST_FRMT_MOVE.0,
            (false, false) => Self::COST_FRMT.0 + Self::COST_FRMT_MOVE.0,
            (true, true) => Self::COST_FRMT_ONE_LINKED.0 + Self::COST_FRMT_MOVE_LINKED.0,
            (false, true) => Self::COST_FRMT_LINKED.0 + Self::COST_FRMT_MOVE_LINKED.0,
        }
    }

    /// A priced FRMT at SKIRT 1-3, its costlier lanes, bills at least the
    /// gate's frozen charge over the table operator it replaces (ADR 0262,
    /// 0343), linked or not.
    pub(super) const FRMT_COVERS_THE_GATE: () = {
        use super::super::kinds::OpKind;
        let op = Self::COST_OP.0;
        assert!(Self::frmt_cost(1, false) >= op + OpKind::Formant.charge(false));
        assert!(Self::frmt_cost(1, true) >= op + OpKind::Formant.charge(true));
    };

    /// A priced NOIS operator, with a link in or without.
    pub const fn nois_cost(linked: bool) -> u32 {
        if linked {
            Self::COST_NOIS_LINKED.0
        } else {
            Self::COST_NOIS.0
        }
    }

    /// A voice's cycles/sample from its patch's shape (spec addendum). An
    /// operator is priced when its LEVEL is above 0 or has a mod route
    /// (`level_routed`): the kernel skips only operators silent all block.
    /// Links are those into priced operators in the union of ALG A and B,
    /// at any MORPH, as the plan runs them all. One block can cost more than
    /// this: a LEVEL ramping down to 0 still runs, and an ALG edit renders
    /// the old plan through its duck block. The 30% reserve absorbs it.
    pub const fn cost(p: &AlgoParams, level_routed: &[bool; OPS]) -> Cost {
        let (a, b) = p.algs();
        let (a, b) = (&ALGORITHMS[a.get() as usize], &ALGORITHMS[b.get() as usize]);
        // A formant or noise band with a link in runs its linked path
        // (`Linked`, as the budget bills it).
        let linked = p.linked();
        let (mut active, mut feedback, mut ops, mut i) = (0u8, 0, 0, 0);
        while i < OPS {
            if p.ops[i].level > 0 || level_routed[i] {
                active |= 1 << i;
                let kind = p.kinds().get(i);
                ops += match kind {
                    OpKind::Table(_) => Self::COST_OP.0,
                    OpKind::Formant => Self::frmt_cost(p.ops[i].skirt, linked.has(i)),
                    OpKind::Noise => Self::nois_cost(linked.has(i)),
                };
                if !p.ops[i].feedback.is_off() && !matches!(kind, OpKind::Noise) {
                    feedback += 1;
                }
            }
            i += 1;
        }
        let (mut links, mut i) = (0, 0);
        while i < OPS {
            links += ((a.mods[i] | b.mods[i]) & active).count_ones();
            i += 1;
        }
        if links > MAX_EDGES as u32 {
            links = MAX_EDGES as u32;
        }
        Cost(Self::COST_BASE.0 + ops + links * Self::COST_LINK.0 + feedback * Self::COST_FEEDBACK.0)
    }

    /// What a fast pitch route (`engines::pitch_ramps`) adds to a voice's
    /// bill (private #164): `COST_RAMP` for every table operator, an upper bound
    /// (the block takes a start increment for each one sounding). The
    /// Instrument bills it once a publish (`part_sound::ramps_in`).
    #[inline(always)]
    pub fn ramp_cost(p: &AlgoParams) -> Cost {
        let tables = (0..OPS)
            .filter(|&i| matches!(p.kinds().get(i), OpKind::Table(_)))
            .count();
        Cost(tables as u32 * Self::COST_RAMP.0)
    }
}

/// A Sound's priced FRMT operators' ratios to the voice's pitch, and what
/// a span past `SPANS_COVERED` costs each: taken once per Part a block, so
/// a voice's own reach is a span count an operator.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpanReach {
    /// 0: not a priced FRMT.
    ratio: [f32; OPS],
    instr: [u32; OPS],
}

impl SpanReach {
    /// Each priced FRMT's ratio at FINE's top where a route moves it
    /// (`fine_top`), and DETUNE at its top always: a few cents, never
    /// worth a lookup.
    pub fn of(p: &AlgoParams, priced: &[bool; OPS], fine_top: &[bool; OPS]) -> Self {
        let l = p.linked();
        let mut r = SpanReach {
            ratio: [0.0; OPS],
            instr: [0; OPS],
        };
        for i in 0..OPS {
            let o = &p.ops[i];
            if p.kinds().get(i) != OpKind::Formant || !(priced[i] || o.level > 0) {
                continue;
            }
            let fine = if fine_top[i] { 15.0 } else { f32::from(o.fine) };
            r.ratio[i] = ratio_at(o.coarse, fine) * DETUNE_TOP;
            r.instr[i] = if l.has(i) {
                AlgoEngine::FIRE_INSTR
            } else {
                AlgoEngine::SPAN_INSTR
            };
        }
        r
    }

    /// Each priced FRMT's spans past `SPANS_COVERED` at its grain clock
    /// for a voice reaching `top_hz`, ADR 0056's cycles a sample, rounded
    /// up.
    pub fn extra(&self, top_hz: f32) -> Cost {
        let instr: u32 = (0..OPS)
            .filter(|&i| self.instr[i] > 0)
            .map(|i| {
                let over = AlgoEngine::spans(top_hz * self.ratio[i])
                    .saturating_sub(AlgoEngine::SPANS_COVERED);
                over * self.instr[i]
            })
            .sum();
        // instr · 1.46 · 1.1 / 64, rounded up.
        Cost((instr * 1606).div_ceil(64_000))
    }
}
