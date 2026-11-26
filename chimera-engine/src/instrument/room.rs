// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Room for a Part's first note (ADR 0343): `AdmitDoor::make_room`'s
//! entry, bank 2's. Its own module so `bank2.x` puts it in an S4 group
//! (ADR 0272: new 0.4 work goes high; S0-S3 is full on ORBIT).

use super::Instrument;
use super::admission::PickAt;
use super::part_terms::Entry;
use crate::hw::Cost;
use crate::voice_alloc::{VoiceIdx, VoiceSet};

impl Instrument {
    /// A Part's first note that the plain pick refused only for its terms
    /// (`entry_terms`): one steal would admit the note alone, two its
    /// terms with it. Takes exactly rule 3's two oldest the note may steal,
    /// never MONO, or none: the second fades out (a shed), the first is the
    /// note's, which waits out its fade billed the costlier of the two
    /// (ADR 0091), so nothing new sounds till both have faded. It frees
    /// room only, from other Parts' voices, so `high_first` and the note's
    /// origin (a re-strike's) don't enter. 0.4's rule 4 everywhere else.
    #[optimize(size)]
    pub(super) fn make_room_in(&mut self, at: PickAt, cost: Cost) -> Option<VoiceIdx> {
        if self.entry(at.part) == Entry::Joins {
            return None;
        }
        // Rule 3's pool; `oldest` never takes a MONO voice.
        let pool = self.alloc.stealable(at.part);
        let first = self.alloc.oldest(pool, false)?;
        let second = self
            .alloc
            .oldest(pool.without(VoiceSet::EMPTY.with(first)), false)?;
        let booked = self.reserved() + self.alloc.live_cost();
        let budget = self.alloc.budget().as_cost();
        let (one_freed, two_freed) = (
            self.alloc.slot(first).cost(),
            self.alloc.slot(second).cost(),
        );
        let note = cost.max(one_freed);
        let one = booked + note <= budget + one_freed;
        let two = booked + self.entry_terms(at.part) + note <= budget + one_freed + two_freed;
        if !(one && two) {
            return None;
        }
        self.alloc.kill(second);
        self.shed(second);
        Some(first)
    }
}
