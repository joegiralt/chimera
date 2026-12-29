// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A block's live note-ons paced by its room (ADR 0366):
//! `AdmitDoor::onset`'s entry, bank 2's, an S4 group (ADR 0272).

use core::sync::atomic::Ordering;

use chimera_hal::SAMPLE_RATE;

use super::{AudioShared, BLOCK_OVERHEAD, Instrument};
use crate::budget::{CONTROL_RESERVE, LOOP_BUILD, PART_REST};
use crate::dsp::drum::sound::HitKernel;
use crate::dsp::drum::types::HitVariety;
use crate::dsp::drum::view::KIT_VIEW;
use crate::dsp::modal::{MAX_STRING_DELAY, ResonatorMode};
use crate::dsp::voice::Voice;
use crate::hw::{AUDIO_BUDGET_PERCENT, Cost};
use crate::note_queue::{NoteEvent, Turn};
use crate::orbit::runner::OrbitRunner;
use crate::params::{EngineType, ParamSnapshot};
use crate::project::{PartId, PartSet};
use crate::{MidiChannel, MidiNote};

/// Percent of the deadline a block's model may reach with its starts:
/// four under the load net's 95 (ADR 0273), the most the model read under
/// the unit (ADR 0366). Eight INIT ALGO keys from silence, 0.4.0's shed,
/// start seven and one.
pub const ONSET_PERCENT: u32 = 91; // the net's 95 less four
/// What a start costs its block over the voice's bill, cycles a sample,
/// fitted to the unit's bursts (rev V, 2026-12-01, ADR 0366): the block's
/// first synth note's (cold code, `recost`; a block of DRUM hits alone
/// reads none, ADR 0383), then each voice's start; STRING's and
/// SYMP's pluck also writes its line, `PLUCK_LINE` a sample of it.
/// `CHECK` is this check's own, a note-on heard or not. Fractions, so
/// the model runs in `f64`, which every count converts to.
pub const FIRST_START: Cost = Cost(550);
pub const CHECK: f64 = 5.0;
pub const START: f64 = 175.0;
/// A DRUM hit's start, cycles a sample (ADR 0383): the unit's excess of
/// the start blocks over the sounding ones, k pads in one block (rev V,
/// main ea6460f6, 2026-12-08). METAL HAT struck alone read 600, the
/// costliest of any block without a choke's fade; TONE KICK's fit over 1
/// to 6 pads 592, NIMBLE BD's 551, PLAIN SINE's 539.
pub const DRUM_START: Cost = Cost(600);
/// What a varied hit's start adds (ADR 0372, 0383): VARIETY 127 at KIT
/// 200 % against 0, read the same way, up to 77 a hit over 2 to 8 pads.
pub const VARIED_START: Cost = Cost(80);
/// What a check reading a DRUM Part's pad costs its block, cycles a sample,
/// when no hit starts from it (ADR 0385): the pad's decode and bill, for a
/// hit that waits or drops, or a NONE pad's note, which starts nothing. Read on the unit (rev V,
/// main 0bb80398, 2026-12-09) as each added INIT hit's dropped check, 81,
/// and NONE note, 77, in the cap's block; rounded up to 5. A started
/// hit's is in `DRUM_START`.
pub const PAD_READ: Cost = Cost(85);
/// A VA voice's start (ADR 0408): fitted to the unit's bursts of one to
/// eight keys from silence at ADR 0404's and 0405's bills (rev V,
/// 2026-12-15), which 70, fitted over the older bills, read up to 4 under.
pub const VA_START: f64 = 115.0;
pub const PLUCK_START: f64 = 165.0;
pub const PLUCK_LINE: f64 = 0.76;
/// The longest line a pluck fills, samples: `MAX_STRING_DELAY`.
pub const LONGEST_LINE: f64 = 981.0;
const _: () = assert!(
    MAX_STRING_DELAY == 981_usize,
    "LONGEST_LINE is MAX_STRING_DELAY"
);

/// Blocks in a row a note-on may wait before a block drops the hits with
/// no room: four (the owner, 2026-12-03, ADR 0366; hits dropped,
/// 2026-12-09, ADR 0383). A synth note waits on, a block at a time: the
/// block that took them all overran on the unit (ADR 0407).
pub const WAIT_CAP: Option<u32> = Some(4);

/// What the live notes a block has started so far cost it to start, and
/// the bookings as its first note-on found them, with each started note's
/// since: read once a block, the check is cheap for every later note.
/// Kept by the shell across blocks (`next_block`), so it counts the blocks
/// in a row a note-on waited.
#[derive(Clone, Copy, Debug, Default)]
pub struct Onsets {
    cost: f64,
    booked: Option<(Cost, PartSet)>,
    /// What this block has started.
    started: Started,
    /// Pads this block read that started no hit: each `PAD_READ`.
    unstarted_reads: u32,
    /// A note-on waited this block.
    waits: bool,
    /// Blocks in a row before this one a note-on waited.
    waited: u32,
}

/// What a block's live note-ons have started so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Started {
    #[default]
    Nothing,
    /// DRUM hits alone: the unit reads no first start's cold code beside
    /// them, `DRUM_START` holds it (ADR 0383).
    Hits,
    /// A synth note, with or without hits: the block pays `FIRST_START`.
    Notes,
}

impl Started {
    /// The first start's cold code the block pays.
    fn first(self) -> Cost {
        match self {
            Started::Notes => FIRST_START,
            Started::Hits | Started::Nothing => Cost::ZERO,
        }
    }
}

impl Onsets {
    /// A note-on starting: its cost and bookings the block's.
    fn start(&mut self, started: Started, cost: f64, booked: (Cost, PartSet)) -> Turn {
        self.started = started;
        self.cost += cost;
        self.booked = Some(booked);
        Turn::Now
    }

    /// No room for a hit: it waits, or past the cap drops (ADR 0383); its
    /// check billed.
    fn no_room(&mut self, capped: bool) -> Turn {
        self.cost += CHECK;
        if capped {
            Turn::Dropped
        } else {
            self.waits = true;
            Turn::Later
        }
    }

    /// Pads this block read that started no hit (ADR 0385): for a hit that
    /// waited or dropped, or a NONE pad's note.
    pub fn unstarted_reads(&self) -> u32 {
        self.unstarted_reads
    }

    /// The block's starts and checks so far and the pads it read for none.
    fn read_cost(&self) -> f64 {
        self.cost + f64::from(PAD_READ.0) * f64::from(self.unstarted_reads)
    }

    /// A new block: its starts and bookings are its own.
    pub fn next_block(&mut self) {
        let waited = if self.waits {
            self.waited.saturating_add(1)
        } else {
            0
        };
        *self = Self {
            waited,
            ..Self::default()
        };
    }
}

/// What starting `note` on `params` costs its block over the voice's bill.
fn start_cost(params: &ParamSnapshot, note: MidiNote) -> f64 {
    match params.engine() {
        EngineType::Va => VA_START,
        EngineType::Modal
            if matches!(
                params.modal().mode,
                ResonatorMode::String | ResonatorMode::Sympathetic
            ) =>
        {
            let pitch = f32::from(note.get()) + params.pitch.semitones();
            let freq = 440.0_f32 * libm::exp2f((pitch - 69.0_f32) / 12.0_f32);
            let line = f64::from(SAMPLE_RATE) / f64::from(freq);
            PLUCK_START + PLUCK_LINE * line.min(LONGEST_LINE)
        }
        // A hit's start is its own (`drum_start`), billed where its pad is read.
        EngineType::Drum => 0.0,
        // Each loop tone builds its period as it starts (ADR 0412).
        EngineType::Prism => START + f64::from(LOOP_BUILD.0 * loops(params)),
        EngineType::Algo | EngineType::Modal | EngineType::Tape => START,
    }
}

/// The loops a PRISM note of `params` builds as it starts: each loop tone
/// that is on, as `PrismEngine::sound_cost` bills its tones. Out of line
/// and for size: bank 2's room.
#[inline(never)]
#[optimize(size)]
fn loops(params: &ParamSnapshot) -> u32 {
    let tones = params.prism().tones.iter();
    let loops = tones.filter(|tone| tone.on && tone.wave.is_loop());
    u32::try_from(loops.count()).unwrap_or(0)
}

/// What a DRUM hit's start costs its block, cycles a sample: `DRUM_START`,
/// and `VARIED_START` more when its hit draws (ADR 0372).
pub fn drum_start(variety: HitVariety) -> Cost {
    if variety.is_none() {
        DRUM_START
    } else {
        DRUM_START + VARIED_START
    }
}

impl Instrument {
    /// Whether `ev`, a live note-on, starts in this block or waits in its
    /// queue for the next: the block's bookings with the note's, its starts
    /// so far and the note's own fit under `ONSET_PERCENT`. A block's first
    /// heard note-on starts, so a queue always empties, unless it is a hit
    /// and a choke or CUT in its own kit is still fading: the fade frees
    /// its room within two blocks (ADR 0379). One on a channel whose
    /// program change waits starts, so a chord's tail plays on the Sound
    /// its head did; and past `WAIT_CAP` blocks of waiting a hit with no
    /// room is dropped (ADR 0383), where a synth note waits on (ADR 0407).
    /// A note past the budget steals or is refused, so its bookings stand;
    /// a hit's are always booked, what it ends fading beside it.
    #[optimize(size)]
    pub(super) fn onset_in(
        &self,
        onsets: &mut Onsets,
        ev: NoteEvent,
        shared: &AudioShared,
    ) -> Turn {
        let heard = shared.mpe.master_of(ev.channel);
        let (booked, sounding) = *onsets.booked.get_or_insert_with(|| self.bookings());
        let budget = self.alloc.budget().as_cost();
        // Cycles a sample stay far under `u32::MAX / 100` at any clock.
        let limit = f64::from(budget.0 / AUDIO_BUDGET_PERCENT * ONSET_PERCENT);
        // The Parts' channel, an MPE member's master: whose program changes.
        let program =
            crate::midi_in::PROGRAM_PENDING.load(Ordering::Relaxed) >> (heard.get() & 15) & 1 != 0;
        let capped = WAIT_CAP.is_some_and(|cap| onsets.waited >= cap);
        let after_a_start = onsets.started != Started::Nothing;
        // After a start, a block with no room left for the cheapest hit
        // decides a note only DRUM Parts hear before reading a pad: a read
        // costs `PAD_READ`, and the cap's block asks every queued hit
        // (ADR 0385).
        let floor = f64::from((BLOCK_OVERHEAD + onsets.started.first() + booked + DRUM_START).0)
            + onsets.read_cost()
            + CHECK;
        if after_a_start && !program && floor > limit && self.only_kits_hear(shared, heard) {
            return onsets.no_room(capped);
        }
        let (mut cost, mut parts) = (CHECK, sounding);
        let (mut bills, mut hits) = (Cost::ZERO, Cost::ZERO);
        // What the notes' bills have come down since the starts were
        // fitted over them (`Voice::start_slack`): booked with the bills,
        // so a start that fits reads as it did.
        let mut slack = Cost::ZERO;
        // A DRUM Part hearing the note has a voice fading out of a choke or
        // CUT (`dying`), billed until its fade ends (`sounding_cost`).
        let mut fade_frees_room = false;
        let mut notes = false;
        // Pads read, and of them NONE pads': what starts no hit leaves its
        // block, `PAD_READ` each (ADR 0385).
        let (mut reads, mut none_reads) = (0, 0);
        let each = shared.parts.iter().zip(PartId::ALL);
        for ((part, id), (bill, terms)) in each.zip(self.costs.iter().zip(&self.part_bills)) {
            if part.mix.channel != heard {
                continue;
            }
            // A hit books its own pad's machine, as `drum_on` bills it, not
            // the kit's costliest (ADR 0287, 0379); a NONE pad starts nothing.
            let (booking, voice) = if part.params.engine() == EngineType::Drum {
                reads += 1;
                let Some(hit) = KIT_VIEW.hit(id, ev.note) else {
                    none_reads += 1;
                    continue;
                };
                fade_frees_room |= self
                    .alloc
                    .slots()
                    .iter()
                    .any(|slot| slot.dying() && slot.part() == Some(id));
                let kernel = HitKernel::Sounding(hit.bill(self.sample_rate));
                cost += f64::from(drum_start(hit.variety()).0);
                (&mut hits, bill.hit(kernel))
            } else {
                // A note is booked a Part at a time, as the allocator
                // admits it: of a layered key the Parts with room get
                // voices and the rest steal or are refused, their
                // bookings standing.
                notes = true;
                cost += start_cost(&part.params, ev.note);
                let rest = if parts.contains(id) {
                    Cost::ZERO
                } else {
                    PART_REST + *terms
                };
                parts = parts.with(id);
                let voice = bill.whole() + rest;
                if booked + bills + voice <= budget {
                    bills = bills + voice;
                    slack = slack + Voice::start_slack(&part.params, &part.mod_state);
                }
                continue;
            };
            *booking = *booking + voice;
            cost += start_cost(&part.params, ev.note);
            if !parts.contains(id) {
                *booking = *booking + PART_REST + *terms;
                parts = parts.with(id);
            }
        }
        // A hit's bookings always stand: what it chokes, CUTs or steals
        // fades beside it (ADR 0379).
        cost += f64::from(slack.0);
        let booked = booked + bills + hits;
        // A note no Part hears, or only NONE pads, starts nothing: only its
        // check and reads are billed.
        let heard_any = cost > CHECK;
        let started = onsets.started.max(match (notes, heard_any) {
            (true, _) => Started::Notes,
            (false, true) => Started::Hits,
            (false, false) => Started::Nothing,
        });
        let load =
            f64::from((BLOCK_OVERHEAD + started.first() + booked).0) + onsets.read_cost() + cost;
        if load > limit && heard_any && (after_a_start || fade_frees_room) && !program {
            // Past the cap a hit with no room is dropped, so the cap's
            // block holds its budget; the older hits took the room first
            // (ADR 0383). A synth note is never dropped: it waits on
            // (ADR 0407).
            onsets.unstarted_reads += reads;
            return onsets.no_room(capped && !notes);
        }
        onsets.unstarted_reads += none_reads;
        onsets.start(started, cost, (booked, parts))
    }

    /// Whether the Parts on `channel` are DRUM Parts, one at least: a note
    /// they hear starts a hit or nothing, never a synth voice.
    fn only_kits_hear(&self, shared: &AudioShared, channel: MidiChannel) -> bool {
        let mut engines = shared
            .parts
            .iter()
            .filter(|part| part.mix.channel == channel)
            .map(|part| part.params.engine());
        engines.next() == Some(EngineType::Drum) && engines.all(|e| e == EngineType::Drum)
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
