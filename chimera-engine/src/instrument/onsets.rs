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
use crate::project::{PartId, PartSet};

/// Percent of the deadline a block's model may reach with its starts:
/// four under the load net's 95 (ADR 0273), the most the model read under
/// the unit (ADR 0366). Eight INIT ALGO keys from silence, 0.4.0's shed,
/// start seven and one.
const ONSET_PERCENT: u32 = 91; // the net's 95 less four
/// What a start costs its block over the voice's bill, cycles a sample,
/// fitted to the unit's bursts (rev V, 2026-12-01, ADR 0366): the block's
/// first (cold code, `recost`), then each voice's start; STRING's and
/// SYMP's pluck also writes its line, `PLUCK_LINE` hundredths a sample.
/// `CHECK` is this check's own, a note-on heard or not.
const FIRST_START: Cost = Cost(550);
const CHECK: Cost = Cost(5);
const START: Cost = Cost(175);
const VA_START: Cost = Cost(70);
const PLUCK_START: Cost = Cost(165);
const PLUCK_LINE: u32 = 76;
/// The longest line a pluck fills, samples.
const LONGEST_LINE: u32 = MAX_STRING_DELAY as u32;

/// What the live notes a block has started so far cost it to start, and
/// the bookings as its first note-on found them, with each started note's
/// since: read once a block, the check is cheap for every later note.
#[derive(Clone, Copy, Debug, Default)]
pub struct Onsets {
    cost: Cost,
    booked: Option<(Cost, PartSet)>,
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
        let (booked, sounding) = *onsets.booked.get_or_insert_with(|| self.bookings());
        let (mut cost, mut bills, mut parts) = (CHECK, Cost::ZERO, sounding);
        for (part, id) in shared.parts.iter().zip(PartId::ALL) {
            if part.mix.channel == heard {
                cost = cost + start_cost(&part.params, ev.note);
                bills = bills + self.costs[id.index()].whole();
                if !parts.contains(id) {
                    bills = bills + PART_REST + self.part_bills[id.index()];
                    parts = parts.with(id);
                }
            }
        }
        let budget = self.alloc.budget().as_cost();
        // A note past the budget steals or is refused: the bookings stand.
        let booked = if booked + bills <= budget {
            booked + bills
        } else {
            booked
        };
        let load = BLOCK_OVERHEAD + FIRST_START + booked + onsets.cost + cost;
        // Cycles a sample stay far under `u32::MAX / 100` at any clock.
        let limit = budget.0 / AUDIO_BUDGET_PERCENT * ONSET_PERCENT;
        // A note no Part hears starts nothing: only the check is billed.
        if load.0 > limit && cost > CHECK && onsets.cost > Cost::ZERO {
            return Turn::Later;
        }
        onsets.cost = onsets.cost + cost;
        onsets.booked = Some((booked, parts));
        Turn::Now
    }

    /// The voices booked and the reserve, and the Parts whose terms it
    /// holds: `reserved` from bank 1's out-of-line pieces alone, which
    /// called here would leave bank 1's inlining.
    fn bookings(&self) -> (Cost, PartSet) {
        let orbit = match self.harmony {
            Some(_) => OrbitRunner::COST + Self::BURST,
            None => Cost::ZERO,
        };
        let reserved = self.bus_cost + CONTROL_RESERVE + self.part_terms() + orbit;
        (self.alloc.sounding_cost() + reserved, self.reserved_parts())
    }
}
