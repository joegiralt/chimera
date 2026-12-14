// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The instrument audio path (instrument-core spec § Audio path): voices per
//! part, mono bus, constant-power pan and level into the part's DAC pair,
//! sends into the FX bus, FX return into DAC pair 1.

#[path = "../common/mod.rs"]
mod common;
use chimera_core::dsp::SendLevel;
use chimera_core::dsp::knobs::Knobs;
use chimera_core::dsp::lfo::LfoClock;
use chimera_core::project::PartId;
use common::{SR, peak};

use chimera_core::dsp::Stereo;
use chimera_core::dsp::algo::params::AlgoParams;
use chimera_core::dsp::algo::waves::WaveId;
use chimera_core::dsp::chorus::ChorusParams;
use chimera_core::dsp::ease::{Ease, ease_coeff, step_of};
use chimera_core::dsp::fx_bus::{FX_SENDS, FxBus};
use chimera_core::dsp::limiter::OUTPUT_GAIN;
use chimera_core::dsp::rev::sync::Tempo;
use chimera_core::dsp::ring::{first_reflection, size_step};
use chimera_core::hw::{DAC_PAIRS, MAX_PARTS, MAX_VOICES};
use chimera_core::instrument::{
    AudioShared, DacBlocks, DacOut, Instrument, MixState, mix_parts, pan_gains,
};
use chimera_core::modulation::ModState;
use chimera_core::note_queue::{NoteEvent, NoteKind};
use chimera_core::params::{EngineType, ParamSnapshot};
use chimera_core::part::{DacPair, PartMode};
use chimera_core::preset::{Performance, Sound};
use chimera_core::{MidiChannel, MidiNote, Velocity};
use chimera_hal::BLOCK_SIZE;
use common::fnv1a;

use std::cell::Cell;

use chimera_core::hw::{AUDIO_BUDGET_PERCENT, BlockBudget, CPU_HZ_REV_V, Cycles, SampleBudget};
use chimera_core::perf::load::{CycleCounter, LoadNet};

/// The budget a voice share of `voice_share` cycles/sample gives, the FX
/// bus's own cost folded in: the smallest `cpu_hz` whose `SampleBudget`
/// rounds up to at least `FxBus::COST + voice_share` (`for_cpu` truncates).
const fn budget_for(voice_share: u32) -> SampleBudget {
    // The bus and the knobs, reserved (ADR 0116), and one sounding Part's
    // fixed overhead (ADR 0343).
    let reserved =
        FxBus::COST.0 + Knobs::RESERVE.0 + LfoClock::RESERVE.0 + chimera_core::budget::PART_REST.0;
    SampleBudget::for_cpu(
        ((reserved + voice_share) as u64 * 4_800_000).div_ceil(AUDIO_BUDGET_PERCENT as u64) as u32,
    )
}

/// The voices' share before the FX diet (7,000 − 3,310), raised with 0.4's
/// ALGO bills (ADR 0343) so TX EPIANO still fits five. After the diet
/// nothing sheds on rev V, so the allocation, stealing and shedding tests
/// here keep the share they were written against, whatever the bus costs.
const VOICE_SHARE: u32 = 3_900;
const BUDGET: SampleBudget = budget_for(VOICE_SHARE);

/// `Voice::cost` of factory Sound `i`, its own params and mod routing —
/// exactly what the allocator prices it at.
fn factory_voice_cost(i: usize) -> u32 {
    let s = chimera_core::factory::factory_sound(i).unwrap();
    chimera_core::dsp::voice::Voice::cost(&s.params, &s.mod_state).0
}

/// Room for the MORPH PAD voices a full-pool SAW LEAD chord's patch edit
/// leaves (two shed) plus the SQR BASS note that steals in next: just
/// enough that the note reuses the dying slot it waits on (ADR 0027)
/// instead of stealing a held one. Derived from `Voice::cost`, not a fixed
/// margin, so a future change to the cost model can't silently flip which
/// slot the note lands on.
fn morph_pad_plus_sqr_bass_budget() -> SampleBudget {
    // And the two Parts' knobs (ADR 0112), and the glide each voice's
    // filter runs while the swapped Sound's knobs settle: admission counts
    // it, shedding doesn't (ADR 0117).
    let glide = chimera_core::dsp::filter::FilterKind::Svf.glide_cost().0;
    budget_for(
        (MAX_VOICES as u32 - 2) * factory_voice_cost(6)
            + factory_voice_cost(5)
            + 2 * Knobs::COST.0
            + chimera_core::budget::PART_REST.0
            + (MAX_VOICES as u32 - 1) * glide,
    )
}

fn on(ch: u8, note: u8) -> NoteEvent {
    NoteEvent {
        channel: MidiChannel::new(ch).unwrap(),
        note: MidiNote::new(note).unwrap(),
        kind: NoteKind::On(Velocity::DEFAULT),
    }
}

fn off(ch: u8, note: u8) -> NoteEvent {
    NoteEvent {
        channel: MidiChannel::new(ch).unwrap(),
        note: MidiNote::new(note).unwrap(),
        kind: NoteKind::Off,
    }
}

use common::InstRig as Rig;

mod goldens;
mod mix;
mod notes;
mod pairs;
mod steals;

/// Bills with every stage run, as with bank 2 closed: these tests' pools
/// and steals were set up on them. The credits (ADR 0404) are
/// `credit_test`'s. Every rig forces them, on its test's own thread.
fn whole_bills() {
    use chimera_core::dsp::skips::{Skip, force};
    force(&[Skip::Credits]);
}

impl Rig {
    fn new() -> Self {
        whole_bills();
        Self::with_budget(BUDGET)
    }
    /// The chip's own budget, for tests that fill the pool rather than the
    /// pre-diet voice share.
    fn rev_v() -> Self {
        whole_bills();
        Self::with_budget(SampleBudget::for_cpu(CPU_HZ_REV_V))
    }
    /// A budget for eight voices of ALGO INIT (rev V's, with the master tape
    /// seven since ADR 0060), so the eight fill it: the pool of twelve is
    /// bigger than the budget.
    fn full_pool() -> Self {
        let mut rig = Self::rev_v();
        let init = AudioShared::default();
        let p = &init.parts[0];
        let voice = chimera_core::dsp::voice::Voice::cost(&p.params, &p.mod_state).0;
        // And two Parts' knobs (ADR 0112): never a ninth voice.
        *rig.inst = Instrument::new(
            SR,
            budget_for(8 * voice + 2 * Knobs::COST.0 + chimera_core::budget::PART_REST.0),
        );
        rig
    }
}

/// The INIT voices rev V's budget holds (ADR 0040): the pool of twelve is
/// not what stops them.
const INIT_VOICES: u8 = 8;

/// Left and right halves of an interleaved pair.
fn lr(pair: &[f32; BLOCK_SIZE * 2]) -> ([f32; BLOCK_SIZE], [f32; BLOCK_SIZE]) {
    (
        core::array::from_fn(|i| pair[2 * i]),
        core::array::from_fn(|i| pair[2 * i + 1]),
    )
}

const CHORD6: [u8; 6] = [48, 55, 60, 64, 67, 72];
/// One note per voice: the pool full.
const CHORD_FULL: [u8; MAX_VOICES] = [48, 52, 55, 60, 64, 67, 72, 76, 79, 84, 88, 91];

fn factory(i: usize) -> Performance {
    let mut perf = Performance::new();
    **perf.edit(PartId::ALL[0]).sound =
        chimera_core::factory::factory_sound(i).expect("factory Sound");
    perf
}

/// The slots holding `note`, and whether each is dying.
fn slots_of(rig: &Rig, note: u8) -> Vec<(usize, bool)> {
    let slots = rig.inst.allocator().slots();
    (0..slots.len())
        .filter(|&v| slots[v].note().map(|n| n.get()) == Some(note))
        .map(|v| (v, slots[v].dying()))
        .collect()
}

/// Part 0 holds a six-note SAW LEAD chord, filling the pool; Parts 1 and 2
/// play SAW LEAD too, Part 1 in `mode`.
fn full_pool(mode: PartMode) -> (Rig, AudioShared) {
    let mut p = factory(4);
    for q in [1, 2] {
        **p.edit(PartId::ALL[q]).sound = chimera_core::factory::factory_sound(4).unwrap();
    }
    p.edit(PartId::ALL[1]).mix.set_mode(mode);
    let shared = AudioShared::from_performance(&p);
    // Three Parts play: room for the two more Parts' fixed overhead
    // (`PART_REST`, ADR 0343) beside the one `budget_for` holds.
    whole_bills();
    let mut rig = Rig::with_budget(budget_for(
        VOICE_SHARE + 2 * chimera_core::budget::PART_REST.0,
    ));
    for n in CHORD6 {
        rig.inst.handle(on(0, n), &shared);
    }
    for _ in 0..4 {
        rig.block(&shared);
    }
    (rig, shared)
}
