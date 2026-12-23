// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The formant budget, derived from the cost model so that ADR 0026's
//! four-voice floor (three with a FRMT, ruled 2026-10-12)
//! holds for the costliest table Sound under the reference heavy routing (`ModRouting::HEAVY`; never typed in). Runtime admission
//! still bills each voice's real cost.

use crate::dsp::algo::algorithms::AlgoId;
use crate::dsp::algo::kinds::{Kinds, OpKind};
use crate::dsp::algo::params::{AlgoOpParams, AlgoParams};
use crate::dsp::algo::plan::OPS;
use crate::dsp::filter::{CLEAN_MOVE_COST, CLEAN_OPEN_COST, FILTER_LEVEL_COST};
use crate::dsp::fx_bus::FxBus;
use crate::dsp::knobs::Knobs;
use crate::dsp::lfo::LfoClock;
use crate::dsp::voice::{HighNote, Voice};
use crate::hw::{Cost, FLOOR_VOICES, FLOOR_VOICES_FORMANT};
use crate::modulation::ModRouting;

const TABLE_OP: AlgoOpParams = {
    let mut o = AlgoOpParams::DEFAULT;
    (o.level, o.feedback) = (99, crate::dsp::algo::params::Fdbk::tx(1));
    o
};

/// A16/A17 with six table operators at LEVEL 99 and FDBK 1: 832.
pub const COSTLIEST_TABLE: AlgoParams =
    AlgoParams::new(AlgoId::A16, AlgoId::A17, 0, Kinds::TABLE, [TABLE_OP; OPS]);

/// What a voice costs beyond its engine at the heaviest routing: its
/// CUTOFF route sweeps CLEAN LP4's open top (ADR 0371).
pub const HEAVY_OVERHEAD: Cost = Cost(
    ModRouting::HEAVY.0
        + CLEAN_MOVE_COST.0
        + CLEAN_OPEN_COST.0
        + FILTER_LEVEL_COST.0
        + Voice::CHAIN_COST.0,
);

/// What a sounding Part costs once, on its first voice, beside its EQ
/// (`part_eq::bill::first_voice`): its knobs (`Knobs::COST`, ADR 0112),
/// its bus, pan, sends and meters, and its voices' shared per-block work.
/// The unit's worst first voice over its row's worst slope (W1 - W0 - W),
/// the costliest row's, rounded up (ADR 0343): unbilled before, it ran in
/// the UI's share (ADR 0262).
pub const PART_FIRST: Cost = Cost(280); // CLEAN MOVE's and LADDER SWEEP's 277 (the 0.4 unit, 2026-11-25, rev V at 480 MHz, 096d58f2, 12 voices)
const _: () = assert!(PART_FIRST.0 >= Knobs::COST.0);

/// `PART_FIRST` less the knobs its first voice's slot carries (ADR 0112):
/// reserved beside the voices once a Part with a booked voice, so a voice
/// stolen from a Part that sounds on frees only its own bill (ADR 0343).
pub const PART_REST: Cost = Cost(PART_FIRST.0 - Knobs::COST.0);

/// What admission reserves beside the bus every block, before any voice:
/// the knobs' settle (ADR 0116) and the LFO clocks (ADR 0135).
pub const CONTROL_RESERVE: Cost = Cost(Knobs::RESERVE.0 + LfoClock::RESERVE.0);

/// `HEAVY_OVERHEAD` and `COSTLIEST_TABLE`'s bill as 0.3 billed them: the
/// formant gate is frozen there (ADR 0262). The bills rose to the unit's
/// worst blocks; the gate didn't, so every patch that loaded still loads,
/// and ADR 0218's floor is no longer guaranteed for the synthetic worst
/// patch.
pub const GATE_HEAVY: Cost = Cost(472);
pub const GATE_TABLE: Cost = Cost(832);
/// The share the gate was worked out of, kept when the share rose to 80 %
/// (ADR 0343), as the bills above: rev V at 0.3's 75 % (ADR 0124).
pub const GATE_SHARE: Cost = Cost(7_500);
const _: () = assert!(
    GATE_SHARE.0 as u64
        == crate::hw::CPU_HZ_REV_V as u64 * 75 / 100 / crate::hw::SAMPLE_RATE as u64
);

/// What the costliest table voice leaves of a share of `floor` voices,
/// for formant and noise operators' charges, less a formant Part's reach
/// (`part` once, `voice` a voice).
const fn formant_budget(floor: u32, part: Cost, voice: Cost) -> Cost {
    Cost(
        (GATE_SHARE.0 - FxBus::COST_TAPE.0 - CONTROL_RESERVE.0 - part.0) / floor
            - GATE_HEAVY.0
            - GATE_TABLE.0
            - voice.0,
    )
}

/// A Sound of tables and noise bands: ADR 0026's four-voice floor.
pub const FORMANT_BUDGET: Cost = formant_budget(FLOOR_VOICES, Cost::ZERO, Cost::ZERO);

/// A Sound with a FRMT: the three-voice floor (ruled 2026-10-12), with
/// recost's reach billed (ADR 0131).
pub const FORMANT_BUDGET_FRMT: Cost = formant_budget(
    FLOOR_VOICES_FORMANT,
    HighNote::PART_COST,
    HighNote::VOICE_COST,
);

/// Formant operators the three-voice budget holds, each with a link into it.
pub const FORMANT_N: u32 = FORMANT_BUDGET_FRMT.0 / OpKind::Formant.charge(true);

/// The same with no link into any: a FRMT carrier's or an unmodulated one's.
pub const FORMANT_N_UNLINKED: u32 = FORMANT_BUDGET_FRMT.0 / OpKind::Formant.charge(false);

/// A PRISM note's bill (`PrismEngine::cost`): its base, each sounding
/// tone and each sounding strike's more, as ADR 0274 bills: ceil(1.1 ×
/// reading) less what the voice already bills (the chain's 83). Unit
/// readings, rev V at 480 MHz, 2026-12-23 (bench-prism on 6c93b695), cycles a
/// sample a voice: SAW LP 335 a one-tone voice, 4 SAW 813 (159.3 a tone,
/// the costliest kind: a loop 142, NOISE 116), GLASS 500 (the costliest
/// strike). A strike bills only while it sounds, up to 150 ms.
pub const TONE_COST: Cost = Cost(176); // ceil(1.1 × 159.3)
pub const PRISM_BASE: Cost = Cost(110); // ceil(1.1 × 335) − 83 − 176
pub const STRIKE_COST: Cost = Cost(181); // ceil(1.1 × 500) − 83 − 110 − 176

/// What building a PRISM loop's period costs the block its note starts
/// in, cycles a sample, as ADR 0274 bills: ceil(1.1 × reading / 64). The
/// reading is the costliest build, VOWEL AH at N36: 116,548 cycles
/// (`Tone::build`, mean of 16; rev V at 480 MHz, 2026-12-23, bench-prism
/// on 6c93b695), a fifth of the block.
pub const LOOP_BUILD: Cost = Cost(2004); // ceil(1.1 × 116,548 / 64)
