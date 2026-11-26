// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Each sounding Part's fixed terms (ADR 0343): its overhead
//! (`PART_REST`), knobs, EQ and RES bank (`part_cost`). `reserved` holds
//! them once the Part sounds, never a voice, so a steal can't credit them;
//! its first note must find room for them. Bank 1's: `reserved` runs it
//! every note and block.

use super::{Instrument, PartAudio};
use crate::budget::PART_REST;
use crate::dsp::fx_bus::FxBus;
use crate::dsp::knobs::Knobs;
use crate::hw::Cost;
use crate::part_eq::bill::SmartBill;
use crate::project::{PartId, PartSet};
use crate::voice_alloc::VoiceIdx;

/// A note's place among its Part's voices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    /// The Part's terms aren't reserved: its note brings them.
    First,
    /// The Part sounds already: its terms are reserved.
    Joins,
}

impl Entry {
    /// `cost` on a Part's first note, nothing on a note that joins it.
    pub(crate) fn once(self, cost: Cost) -> Cost {
        match self {
            Entry::First => cost,
            Entry::Joins => Cost::ZERO,
        }
    }
}

impl Instrument {
    /// Each Part with a booked voice, or one still heard on its bus (a
    /// voice stolen from it fading out): those whose terms `reserved` holds.
    #[inline(never)]
    #[optimize(size)]
    fn reserved_parts(&self) -> PartSet {
        let mut parts = self.alloc.booked_parts();
        // A stolen voice is booked to its new Part at once, and fades on
        // its old one's bus till then.
        for (idx, heard) in self.sounding.iter().enumerate() {
            if let Some(part) = heard.filter(|_| self.voices[idx].is_active()) {
                parts = parts.with(part);
            }
        }
        parts
    }

    /// The terms of each Part in `reserved_parts`.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn part_terms(&self) -> Cost {
        self.reserved_parts()
            .iter()
            .map(|part| PART_REST + self.part_bills[part.index()])
            .sum()
    }

    #[optimize(size)]
    pub(super) fn entry(&self, part: PartId) -> Entry {
        if self.reserved_parts().contains(part) {
            Entry::Joins
        } else {
            Entry::First
        }
    }

    /// What a note on `part` must find room for beside its voice: the
    /// Part's terms, on its first note.
    pub(super) fn entry_terms(&self, part: PartId) -> Cost {
        self.entry(part)
            .once(PART_REST + self.part_bills[part.index()])
    }

    /// Whether a first note on `part`, `cost` a voice, may take `voice`
    /// beside the terms `reserved` now holds: a voice of another Part's
    /// bills the costlier of the note and its fade till the note starts
    /// (`fade_from`, ADR 0091). The allocator credits the victim whole, as
    /// 0.4's did, which holds only while nothing new is reserved: a note
    /// joining its Part is judged as 0.4 judged it.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn fade_fits(
        &self,
        voice: VoiceIdx,
        part: PartId,
        (cost, reserved): (Cost, Cost),
    ) -> bool {
        let slot = self.alloc.slot(voice);
        let fades = !slot.is_free() && !slot.dying() && slot.part() != Some(part);
        if self.entry(part) == Entry::Joins || !fades || cost >= slot.cost() {
            return true;
        }
        reserved + self.alloc.live_cost() <= self.alloc.budget().as_cost()
    }

    /// What every block reserves beside the voices but ORBIT's: the bus,
    /// the reverb TYPE's and the delay's extras, the control reserve, and
    /// each sounding Part's terms.
    pub(super) fn fixed_reserve(&self) -> Cost {
        FxBus::COST + self.rev_extra + crate::budget::CONTROL_RESERVE + self.part_terms()
    }

    /// A sounding Part's terms past `PART_REST`: its knobs (ADR 0112),
    /// RES's cold bank (`BANK_FIRST`) and its EQ with SMART EQ's bands
    /// (ADR 0296).
    #[inline(never)]
    pub(super) fn part_cost(part: &PartAudio, smart: SmartBill, id: PartId) -> Cost {
        use crate::part_eq::smart::PartKind;
        Knobs::COST
            + crate::dsp::engines::EngineSlot::first_voice(&part.params)
            + crate::part_eq::bill::first_voice(
                part.mix.eq,
                part.mix.role,
                PartKind::of(part.params.engine()),
                smart,
                id,
            )
    }

    /// Each Part's terms past `PART_REST` from `shared` (`part_bills`).
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn bill_parts(&mut self, shared: &super::AudioShared, smart: SmartBill) {
        for part in PartId::ALL {
            self.part_bills[part.index()] =
                Self::part_cost(&shared.parts[part.index()], smart, part);
        }
    }

    /// `part_terms`: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn part_terms_now(&self) -> Cost {
        self.part_terms()
    }
}
