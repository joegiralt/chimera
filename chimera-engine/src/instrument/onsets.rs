// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A block's live note-ons paced by its room (ADR 0366):
//! `AdmitDoor::onset`'s entry, bank 2's, an S4 group (ADR 0272).

use chimera_hal::SAMPLE_RATE;

use super::{AudioShared, BLOCK_OVERHEAD, Instrument};
use crate::MidiNote;
use crate::budget::{CONTROL_RESERVE, PART_REST};
use crate::dsp::modal::{MAX_STRING_DELAY, ResonatorMode};
use crate::dsp::note_to_freq;
use crate::hw::{AUDIO_BUDGET_PERCENT, Cost};
use crate::note_queue::{NoteEvent, Turn};
use crate::orbit::runner::OrbitRunner;
use crate::params::{EngineType, ParamSnapshot};

/// Percent of the deadline a block's model may reach with its starts:
/// under the load net's 95 (ADR 0273), and over the 93 eight INIT ALGO
/// keys from silence read on rev V, so they still start in one block.
const ONSET_PERCENT: u32 = 94; // the net's 95 less one
/// What a start costs its block over the voice's bill, cycles a sample,
/// fitted to the unit's bursts (rev V, 2026-12-01, ADR 0366): the block's
/// first (cold code, `recost`), then each voice's start; STRING's and
/// SYMP's pluck also writes its line, `PLUCK_LINE` hundredths a sample.
const FIRST_START: Cost = Cost(550);
const START: Cost = Cost(175);
const VA_START: Cost = Cost(70);
const PLUCK_START: Cost = Cost(165);
const PLUCK_LINE: u32 = 76;
/// The longest line a pluck fills, samples.
const LONGEST_LINE: u32 = MAX_STRING_DELAY as u32;

/// What the live notes a block has started so far cost it to start.
#[derive(Clone, Copy, Debug, Default)]
pub struct Onsets {
    cost: Cost,
}

/// What starting `note` on `params` costs its block over the voice's bill.
fn start_cost(params: &ParamSnapshot, note: MidiNote) -> Cost {
    match params.engine() {
        EngineType::Va => VA_START,
        EngineType::Modal
            if matches!(
                params.modal.mode,
                ResonatorMode::String | ResonatorMode::Sympathetic
            ) =>
        {
            let pitch = f32::from(note.get()) + params.pitch.semitones();
            let freq = note_to_freq(crate::dsp::clampf(pitch, 0.0, 127.0) as u8);
            let line = (SAMPLE_RATE as f32 / freq) as u32;
            Cost(PLUCK_START.0 + PLUCK_LINE * line.min(LONGEST_LINE) / 100)
        }
        EngineType::Algo | EngineType::Modal | EngineType::Tape | EngineType::Drum => START,
    }
}

impl Instrument {
    /// Whether `ev`, a live note-on, starts in this block or waits in its
    /// queue for the next: the block's bookings with the note's, its starts
    /// so far and the note's own fit under `ONSET_PERCENT`. A block's first
    /// always starts, so a queue always empties. A note past the budget
    /// steals or is refused, so the bookings stand.
    #[optimize(size)]
    pub(super) fn onset_in(
        &self,
        onsets: &mut Onsets,
        ev: NoteEvent,
        shared: &AudioShared,
    ) -> Turn {
        let heard = shared.mpe.master_of(ev.channel);
        // `reserved` and `entry_terms` from bank 1's out-of-line pieces
        // alone: called here, those two would leave bank 1's inlining.
        let sounding = self.reserved_parts();
        let (mut cost, mut bills) = (Cost::ZERO, Cost::ZERO);
        for (part, id) in shared.parts.iter().zip(crate::project::PartId::ALL) {
            if part.mix.channel == heard {
                cost = cost + start_cost(&part.params, ev.note);
                bills = bills + self.costs[id.index()].whole();
                if !sounding.contains(id) {
                    bills = bills + PART_REST + self.part_bills[id.index()];
                }
            }
        }
        let orbit = match self.harmony {
            Some(_) => OrbitRunner::COST + Self::BURST,
            None => Cost::ZERO,
        };
        let reserved = self.bus_cost + CONTROL_RESERVE + self.part_terms() + orbit;
        let budget = self.alloc.budget().as_cost();
        let before = self.alloc.sounding_cost() + reserved;
        let booked = if before + bills <= budget {
            before + bills
        } else {
            before
        };
        let load = BLOCK_OVERHEAD + FIRST_START + booked + onsets.cost + cost;
        // Cycles a sample stay far under `u32::MAX / 100` at any clock.
        let limit = budget.0 / AUDIO_BUDGET_PERCENT * ONSET_PERCENT;
        if load.0 > limit && cost > Cost::ZERO && onsets.cost > Cost::ZERO {
            return Turn::Later;
        }
        onsets.cost = onsets.cost + cost;
        Turn::Now
    }
}
