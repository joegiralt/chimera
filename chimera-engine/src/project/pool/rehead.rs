// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::store::VolumeId;

use super::super::sources::{SOURCE_HEAD, SourceEntry, SourceId, SourceRef};
use super::{Pool, SrcSlot, StreamRefused, deadline};
use crate::source_table::{Answer, GATE_ACK_TIMEOUT_MS};
use crate::stream::layout::StreamFile;
use crate::stream::registry::{RowRefused, StreamRegistry};

impl Pool {
    #[optimize(size)]
    pub(in crate::project) fn set_streams(&mut self, r: &'static StreamRegistry) {
        self.arena.set_streams(r);
    }

    /// `source_commit` for a streamed source whose file is on volume `on`
    /// (the rows already there are on it: `Project::follow_card`): its
    /// file's row goes in the registry first, so the card can read it
    /// before any voice finds the pool row (slice 1 § 5.5). Nothing is
    /// published on a refusal.
    #[optimize(size)]
    pub(in crate::project) fn source_commit_streamed(
        &mut self,
        r: SourceRef,
        len: usize,
        file: StreamFile,
        on: VolumeId,
    ) -> Result<SourceId, StreamRefused> {
        let reg = self.arena.streams().ok_or(StreamRefused::Full)?;
        let first = |s| {
            reg.insert(s, file).map_err(|e| match e {
                RowRefused::Full => StreamRefused::Full,
                RowRefused::Taken => StreamRefused::Taken,
            })
        };
        let undo = |pool: &mut Pool, s: SourceId| {
            // SAFETY: `s`'s pool row was never published, so no voice
            // reached its stream row through it. A card read of a stale
            // ring that names `s` may hold the row: `clear` leaves a held
            // row and says so.
            if !unsafe { reg.clear(s) } {
                // Freed on a later pass, as `rehead_beside`'s drain.
                pool.sources.owed = pool.sources.owed.with(s);
            }
        };
        let id = self.commit_with(r, len, first, undo)?;
        self.streams_on = Some(on);
        Ok(id)
    }

    /// Whether source `s`'s heads can be re-staged now (private #598): no voice
    /// holds it (in place), or a free slot and stream row wait for them
    /// beside it.
    #[optimize(size)]
    pub fn can_rehead(&self, s: SourceId) -> bool {
        self.table().sounding() & s.bit() == 0
            || self.free_source().is_some() && self.streams().is_some_and(|r| r.has_room())
    }

    /// Source `s`'s heads re-staged (slice 1 § 5.6): the `len` bytes
    /// `source_staging` holds become its heads. With no voice on `s` they
    /// replace its row in place, under the gate. While a note holds it
    /// they go in beside it (private #598): a free id on the same stream file
    /// takes them, and `s` retires (ADR 0087), so its notes finish on the
    /// old heads, never cut, while new notes find the new id at once. The
    /// id the heads are under; `None`, nothing moved, when `s` sounds and
    /// no slot or stream row is free.
    #[optimize(size)]
    pub(in crate::project) fn source_rehead(
        &mut self,
        s: SourceId,
        len: usize,
        within: &mut dyn FnMut() -> bool,
    ) -> Option<SourceId> {
        let SrcSlot::Live(old) = self.sources.slots[s.index()] else {
            return None;
        };
        if self.table().sounding() & s.bit() == 0 && self.rehead_in_place(s, old, len, within) {
            return Some(s);
        }
        self.rehead_beside(s, old, len)
    }

    /// `s`'s row rewritten under an acked gate; a nack (a note started on
    /// it) or a timeout moves nothing.
    #[optimize(size)]
    fn rehead_in_place(
        &mut self,
        s: SourceId,
        old: SourceEntry,
        len: usize,
        within: &mut dyn FnMut() -> bool,
    ) -> bool {
        let table = self.table();
        let Ok(to) = self.arena.source_stage(SOURCE_HEAD + len) else {
            return false;
        };
        to[..SOURCE_HEAD].fill(0);
        to[..SourceRef::LEN].copy_from_slice(&old.r.to_bytes());
        let epoch = table.close_gate(s.bit());
        let mut done = false;
        if table.wait(epoch, within) == Answer::Acked
            && let Ok(offset) = self.arena.source_alloc(SOURCE_HEAD + len)
        {
            let held = len as u32;
            table.publish(s, offset + SOURCE_HEAD as u32, held, old.r.rate);
            self.arena
                .source_free_pending(old.offset, SOURCE_HEAD + old.held as usize);
            self.sources.slots[s.index()] = SrcSlot::Live(SourceEntry {
                r: old.r,
                held,
                offset,
            });
            done = true;
        }
        table.open_gate();
        done
    }

    /// The heads published under a free id streaming `s`'s file, then `s`
    /// retired: no gate, as nothing the audio reads moves.
    #[optimize(size)]
    fn rehead_beside(&mut self, s: SourceId, old: SourceEntry, len: usize) -> Option<SourceId> {
        let reg = self.arena.streams()?;
        let file = *reg.get(s)?;
        let to = self.free_source()?;
        reg.insert(to, file).ok()?;
        if self.source_put(to, old.r, len, |_| Some(len)) != Ok(true) {
            // SAFETY: `to`'s pool row was never published, so no voice and
            // no card read has its stream row.
            if !unsafe { reg.clear(to) } {
                // A stale ring's read holds it: drained on a later pass,
                // the slot kept from reuse till then.
                let since = self.table().blocks();
                self.sources.slots[to.index()] = SrcSlot::Draining { since };
            }
            return None;
        }
        self.source_free(s);
        Some(to)
    }

    /// `source_rehead` against the pool's clock.
    #[optimize(size)]
    pub(in crate::project) fn source_rehead_timed(
        &mut self,
        s: SourceId,
        len: usize,
    ) -> Option<SourceId> {
        self.source_rehead(s, len, &mut deadline(self.clock, GATE_ACK_TIMEOUT_MS))
    }
}
