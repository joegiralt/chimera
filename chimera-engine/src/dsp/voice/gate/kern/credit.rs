// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the chain's skips leave unspent of a voice's bill (ADR 0404). The
//! terms a voice bills cover its chain with every stage run: all three
//! ENVs, CLEAN's cascade, two tables a read, Envelope B's costliest
//! block. A Sound whose settings and routes keep a
//! stage from running (ADR 0362, 0373, 0374) gets that stage's reading
//! back, each term at or under what the unit read it saves and under what
//! every row it applies to leaves over its reading (rev V at 480 MHz, 12
//! voices, 2026-12-14: the worst marginal slope and the top voice, ADR
//! 0262). Read from the Sound and its routes, as the bill is. A knob
//! glides to its stored value over some 250 blocks, and the stage runs
//! until it lands: while a Part's CUTOFF, RES or an operator LEVEL
//! glides, its voices get the filter's and the sines' credits back on
//! their bills (`withheld`, ADR 0112).
//!
//! Bank 2's, with the gate's bill: bank 1 passes its sum through
//! `GateDoor::cost` and keeps it whole while the door is closed.

use crate::dsp::algo::algorithms::plan;
use crate::dsp::algo::kinds::OpKind;
use crate::dsp::algo::waves::WaveId;
use crate::dsp::engines::pitch_ramps;
use crate::dsp::filter::clean::OpenTop;
use crate::dsp::filter::{FilterKind, FilterMode};
use crate::dsp::modulator::{EnvSlot, EnvType, FuncMode};
use crate::dsp::voice::Voice;
use crate::hw::Cost;
use crate::modulation::{ModSource, ModState, VCA};
use crate::params::{EngineType, ParamSnapshot};

/// Cycles a sample a voice's bill gives back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Credit(u32);

impl Credit {
    const NONE: Credit = Credit(0);
    /// CLEAN LP4 resting fully open runs no cascade (ADR 0374): LP4 10K −
    /// 1 OP reads 76 (W), 69 at the top voice.
    const CLEAN_RESTS: Credit = Credit(65);
    /// A sine operator among sines reads one table (ADR 0362): (A16+17 −
    /// A16+17 S) / 6 reads 15, the least of the sine rows against their
    /// twins by W (1 OP 21, 6 OP 23).
    const SINE: Credit = Credit(15);
    /// Envelope B on the VCA in ENV mode runs a segment a loop and never
    /// LFO FREE's glide (ADR 0362), `ModRouting::ENV_B`'s row: B GLIDE − B
    /// CURVE reads 48 (W), 34 at the top voice; B LFO, billed as B GLIDE,
    /// keeps the whole term.
    const B_ENV: Credit = Credit(30);

    /// An ENV slot no route reads is not run (ADR 0373). 3 ENV RD − 3 VEL
    /// RD reads 25 a slot on ALGO; the credit is what every ALGO row
    /// with all three unread still leaves over its reading (3 LFO, with
    /// CLEAN at rest: 124 to its top voice, less CLEAN's 70), and on VA
    /// what the MODE rows' top voices do (PHASE 52, BITS 53).
    const fn env_unread(engine: Chain) -> Credit {
        match engine {
            Chain::Algo => Credit(15),
            Chain::Va => Credit(10),
        }
    }

    const fn times(self, count: u32) -> Credit {
        Credit(self.0 * count)
    }

    const fn and(self, other: Credit) -> Credit {
        Credit(self.0 + other.0)
    }

    /// The credit as a cost.
    pub(super) fn off_by(self) -> Cost {
        Cost(self.0)
    }

    /// `bill` less the credit; a bill never goes under 0.
    pub(super) fn off(self, bill: Cost) -> Cost {
        Cost(bill.0.saturating_sub(self.0))
    }

    /// The credits of a voice playing `params` under `mods`. None on
    /// MODAL, TAPE and DRUM: no row of theirs reads a stage both ways,
    /// TAPE's and DRUM's bills were read with the skips taken (ADR 0383,
    /// 0384), and a DRUM hit runs its Part's modulators for its pads.
    pub(super) fn of(params: &ParamSnapshot, mods: &ModState) -> Credit {
        match params.engine() {
            EngineType::Algo => Self::envs(Chain::Algo, mods)
                .and(Self::sines(params, mods))
                .and(Self::filter(params, mods))
                .and(Self::env_b(params, mods)),
            EngineType::Va => Self::envs(Chain::Va, mods),
            EngineType::Modal | EngineType::Tape | EngineType::Drum => Credit::NONE,
        }
    }

    /// The ENV slots no route names, at any amount (`sources_read`). The
    /// LFOs keep their bill: the LFO page runs its Part's for the
    /// playhead, read or not.
    fn envs(engine: Chain, mods: &ModState) -> Credit {
        let read = mods.sources_read();
        let unread = EnvSlot::ALL
            .into_iter()
            .filter(|&slot| read & (1 << ModSource::of_env(slot).index()) == 0)
            .map(|_| 1)
            .sum();
        Credit::env_unread(engine).times(unread)
    }

    /// CLEAN LP4 with CUTOFF at the top and only a knob to move it.
    fn filter(params: &ParamSnapshot, mods: &ModState) -> Credit {
        let filter = &params.filter;
        if filter.kind() == FilterKind::Svf
            && filter.mode() == FilterMode::Lp24
            && OpenTop::rests(filter.cutoff)
            && Voice::filter_still(params, mods)
        {
            Credit::CLEAN_RESTS
        } else {
            Credit::NONE
        }
    }

    /// What `of` took that still runs while knobs glide (ADR 0112): the
    /// filter's under a gliding CUTOFF or RES, the sines' under a gliding
    /// operator LEVEL (a table on its way to 0 still reads two).
    pub(super) fn withheld(params: &ParamSnapshot, mods: &ModState, gliding: Glides) -> Credit {
        if params.engine() != EngineType::Algo {
            return Credit::NONE;
        }
        let filter = if gliding.filter {
            Self::filter(params, mods)
        } else {
            Credit::NONE
        };
        let sines = if gliding.levels {
            Self::sines(params, mods)
        } else {
            Credit::NONE
        };
        filter.and(sines)
    }

    /// Each ENV slot of type B in ENV mode on the VCA.
    fn env_b(params: &ParamSnapshot, mods: &ModState) -> Credit {
        let on_vca = mods.routes_into(VCA);
        let slots = EnvSlot::ALL
            .into_iter()
            .filter(|&slot| on_vca & (1 << ModSource::of_env(slot).index()) != 0)
            .filter(|&slot| {
                params
                    .envelopes
                    .get(slot.index())
                    .is_some_and(|env| env.env_type == EnvType::B && env.func.mode == FuncMode::Env)
            })
            .map(|_| 1)
            .sum();
        Credit::B_ENV.times(slots)
    }

    /// Each sounding sine operator while every sounding table is one (the
    /// kernel's `reads_one`): LEVEL above 0 or routed. None where the
    /// kernel never takes that loop: a fast pitch route ramps the
    /// increments (`render_ramped`), and a link read a sample late runs
    /// sample by sample (`render_samples`).
    fn sines(params: &ParamSnapshot, mods: &ModState) -> Credit {
        let (alg_a, alg_b) = params.algo.algs();
        if pitch_ramps(mods) || plan(alg_a, alg_b).delayed != 0 {
            return Credit::NONE;
        }
        let routed = mods.algo_levels_routed();
        let kinds = params.algo.kinds();
        let sounding = || {
            params
                .algo
                .ops
                .iter()
                .zip(routed)
                .enumerate()
                .filter(|(_, (op, routed))| op.level > 0 || *routed)
                .filter_map(|(op, _)| match kinds.get(op) {
                    OpKind::Table(wave) => Some(wave),
                    OpKind::Formant | OpKind::Noise => None,
                })
        };
        if sounding().all(|wave| wave == WaveId::W1) {
            Credit::SINE.times(sounding().map(|_| 1).sum())
        } else {
            Credit::NONE
        }
    }
}

/// Which of a Part's knobs glide toward their stored values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Glides {
    /// CUTOFF or RES.
    pub filter: bool,
    /// An operator's LEVEL.
    pub levels: bool,
}

/// The engines whose chain rows read an unread ENV slot's saving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chain {
    Algo,
    Va,
}
