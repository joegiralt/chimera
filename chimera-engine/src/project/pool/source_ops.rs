// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::arena::{Cost, GateAcked, Shift};
use super::super::sources::{
    Absence, SOURCE_HEAD, SourceEntry, SourceId, SourceRef, SourceSet, source_cost,
};
use super::{Pool, PoolFull, Sources, SrcSlot, deadline, drain_ms};
use crate::source_table::{Answer, GATE_ACK_TIMEOUT_MS};

impl Pool {
    /// Source `r` with its `held` bytes; an identical source already held
    /// is shared, and an absent one takes the bytes in its own slot.
    /// Refused, with nothing moved, when the gap can't take it, or when
    /// every slot is taken (`free` then reads 0).
    #[optimize(size)]
    pub(in crate::project) fn source_store(
        &mut self,
        r: SourceRef,
        held: &[u8],
    ) -> Result<SourceId, PoolFull> {
        if held.is_empty() {
            return self.source_absent(r).ok_or(PoolFull {
                needs: Cost::default(),
                free: Cost::default(),
            });
        }
        let found = self.find_source(r);
        if let Some(s) = found.filter(|&s| self.source(s).is_some_and(|e| !e.absent())) {
            return Ok(s);
        }
        let Some(s) = found.or_else(|| self.free_source()) else {
            return Err(PoolFull {
                needs: source_cost(held.len()),
                free: Cost::default(),
            });
        };
        self.source_put(s, r, held.len(), |to| {
            to[..held.len()].copy_from_slice(held);
            Some(held.len())
        })?;
        Ok(s)
    }

    /// Absent source `s` takes the held bytes `fill` writes straight into
    /// the gap (a load's card read), at least `len`; `fill` says how many.
    /// They publish only when `fill` says they are good: `Ok(false)` leaves
    /// `s` absent. Refused, with nothing moved, when the gap can't take
    /// `len`.
    #[optimize(size)]
    pub(in crate::project) fn source_fill(
        &mut self,
        s: SourceId,
        len: usize,
        fill: impl FnOnce(&mut [u8]) -> Option<usize>,
    ) -> Result<bool, PoolFull> {
        match self.source(s) {
            Some(e) if e.absent() => self.source_put(s, e.r, len, fill),
            _ => Ok(false),
        }
    }

    /// Slot `s` holds `r` with the bytes `fill` writes, at least `len`,
    /// staged in the whole gap (a zone set's layout is known only once its
    /// file is read) and published only if `fill` gives their length.
    #[optimize(size)]
    pub(super) fn source_put(
        &mut self,
        s: SourceId,
        r: SourceRef,
        len: usize,
        fill: impl FnOnce(&mut [u8]) -> Option<usize>,
    ) -> Result<bool, PoolFull> {
        let needs = source_cost(len);
        let free = self.arena.gap();
        if needs > free {
            return Err(PoolFull { needs, free });
        }
        // A free slot means a free arena row: retired holes keep theirs.
        let busy = |_| PoolFull {
            needs,
            free: Cost::default(),
        };
        let to = self
            .arena
            .source_stage(free.bytes() as usize)
            .map_err(busy)?;
        let (head, bytes) = to.split_at_mut(SOURCE_HEAD);
        head.fill(0);
        head[..SourceRef::LEN].copy_from_slice(&r.to_bytes());
        let least = len;
        let Some(len) = fill(bytes) else {
            return Ok(false);
        };
        debug_assert!(
            least <= len && len <= bytes.len(),
            "fill gave {len} B, at least {least}"
        );
        let offset = self.arena.source_alloc(SOURCE_HEAD + len).map_err(busy)?;
        let held = len as u32;
        self.sources.slots[s.index()] = SrcSlot::Live(SourceEntry { r, held, offset });
        self.sources.gens[s.index()] = self.sources.gens[s.index()].wrapping_add(1);
        self.table()
            .publish(s, offset + SOURCE_HEAD as u32, held, r.rate);
        Ok(true)
    }

    /// Source `r` as an absent entry: its ref kept, no bytes, cost 0. The
    /// slot `r` already has, if any; `None` with every slot taken.
    #[optimize(size)]
    pub(in crate::project) fn source_absent(&mut self, r: SourceRef) -> Option<SourceId> {
        if let Some(s) = self.find_source(r) {
            return Some(s);
        }
        let s = self.free_source()?;
        self.sources.slots[s.index()] = SrcSlot::Absent(r, Absence::Missing);
        self.sources.gens[s.index()] = self.sources.gens[s.index()].wrapping_add(1);
        Some(s)
    }

    /// Why absent source `s` holds no bytes; `None` unless it is absent.
    #[optimize(size)]
    pub fn absence(&self, s: SourceId) -> Option<Absence> {
        match self.sources.slots[s.index()] {
            SrcSlot::Absent(_, why) => Some(why),
            _ => None,
        }
    }

    #[optimize(size)]
    pub(in crate::project) fn mark_absent(&mut self, s: SourceId, why: Absence) {
        if let SrcSlot::Absent(_, w) = &mut self.sources.slots[s.index()] {
            *w = why;
        }
    }

    /// Where a card-row load stages `len` held bytes, pass by pass (TAPE
    /// Task 17): past a row's head at the gap's bottom, as `source_put`
    /// lays them, with the arena offset there, so a load sees the gap
    /// move under it. `None` when they don't fit or every row is taken.
    #[optimize(size)]
    pub(in crate::project) fn source_staging(&mut self, len: usize) -> Option<(u32, &mut [u8])> {
        let at = self.arena.src_end();
        let to = self.arena.source_stage(SOURCE_HEAD + len).ok()?;
        Some((at, &mut to[SOURCE_HEAD..]))
    }

    /// The `len` bytes `source_staging` holds, published as source `r`:
    /// into its absent slot, or a free one. An `r` already held is shared.
    #[optimize(size)]
    pub(in crate::project) fn source_commit(
        &mut self,
        r: SourceRef,
        len: usize,
    ) -> Result<SourceId, PoolFull> {
        self.commit_with(r, len, |_| Ok(()), |_, _| {})
    }

    /// `source_commit`, with `first` run on the slot before its row is
    /// published: its refusal publishes nothing, and `undo` takes it back
    /// if the publish then fails.
    #[optimize(size)]
    pub(super) fn commit_with<E: From<PoolFull>>(
        &mut self,
        r: SourceRef,
        len: usize,
        first: impl FnOnce(SourceId) -> Result<(), E>,
        undo: impl FnOnce(&mut Self, SourceId),
    ) -> Result<SourceId, E> {
        let found = self.find_source(r);
        if let Some(s) = found.filter(|&s| self.source(s).is_some_and(|e| !e.absent())) {
            return Ok(s);
        }
        let s = found.or_else(|| self.free_source()).ok_or(PoolFull {
            needs: source_cost(len),
            free: Cost::default(),
        })?;
        first(s)?;
        if let Err(e) = self.source_put(s, r, len, |_| Some(len)) {
            undo(self, s);
            return Err(e.into());
        }
        Ok(s)
    }

    #[optimize(size)]
    pub(in crate::project) fn free_source(&self) -> Option<SourceId> {
        SourceId::ALL.into_iter().find(|&s| {
            matches!(self.sources.slots[s.index()], SrcSlot::Empty)
                && !self.sources.owed.contains(s)
        })
    }

    /// Takes source `s` out of the index. Its bytes become a pending hole
    /// and its row stays live until `source_pass` compacts it: a voice
    /// may still hold it, and is never cut.
    #[optimize(size)]
    pub(in crate::project) fn source_free(&mut self, s: SourceId) {
        let e = match self.sources.slots[s.index()] {
            SrcSlot::Live(e) => Some(e),
            SrcSlot::Absent(..) => None,
            _ => return,
        };
        self.sources.gens[s.index()] = self.sources.gens[s.index()].wrapping_add(1);
        self.sources.slots[s.index()] = if let Some(e) = e {
            self.arena
                .source_free_pending(e.offset, SOURCE_HEAD + e.held as usize);
            SrcSlot::Retired { offset: e.offset }
        } else {
            SrcSlot::Empty
        };
    }

    /// The ids at or above arena `offset`: what closing the hole there
    /// moves (ADR 0087's `above`).
    #[optimize(size)]
    fn above(&self, offset: u32) -> u32 {
        SourceId::ALL
            .into_iter()
            .filter(|s| match self.sources.slots[s.index()] {
                SrcSlot::Live(e) => e.offset >= offset,
                SrcSlot::Retired { offset: o } => o >= offset,
                SrcSlot::Empty | SrcSlot::Absent(..) | SrcSlot::Draining { .. } => false,
            })
            .fold(0, |m, s| m | s.bit())
    }

    /// ADR 0087's sequence, whole, in one call, for the lowest pending
    /// hole with no source at or above it sounding (none: nothing): close
    /// the gate on those sources, wait for the audio's answer while
    /// `within` says so (it answers within two blocks), and on an ack close
    /// that hole and every one above it. A nack (a voice holds a moving id) or a timeout moves
    /// nothing. The gate is open again on return, always. True when a
    /// hole closed. Through `dyn`, so every caller shares one copy.
    #[inline(never)]
    // Not size-optimised: at size it keeps `within`'s vtable, which a bank-2
    // caller's closure (the bench's) leaves in bank 1 pointing over the door (ADR 0267).
    pub(in crate::project) fn source_pass(&mut self, within: &mut dyn FnMut() -> bool) -> bool {
        self.drain_retired();
        let table = self.table();
        // The lowest hole nothing at or above sounds: a voice low in the
        // arena pins only the holes below it.
        let sounding = table.sounding();
        let Some((from, moving)) = self
            .arena
            .holes()
            .map(|h| (h.offset, self.above(h.offset)))
            .find(|&(_, above)| sounding & above == 0)
        else {
            return false;
        };
        let epoch = table.close_gate(moving);
        let mut moved = false;
        if table.wait(epoch, within) == Answer::Acked {
            // No voice holds a moving source, and none can start on one
            // until the gate opens: each hole from `from` up closes too.
            loop {
                let next = self.arena.holes().find(|h| h.offset >= from);
                let Some(h) = next else {
                    break;
                };
                let moves =
                    SourceId::ALL.map(|s| self.source_offset(s).filter(|_| moving & s.bit() != 0));
                // A re-head's old bytes (`source_rehead`, TAPE's only): no
                // slot's, and no row points at them, so nothing reads them.
                let orphan = cfg!(feature = "tape")
                    && SourceId::ALL
                        .iter()
                        .all(|&s| self.source_offset(s) != Some(h.offset));
                let ready = |o: u32| (orphan && o == h.offset) || moves.contains(&Some(o));
                let Some(shift) = self
                    .arena
                    .source_compact_at(h.offset, GateAcked::after_ack(ready))
                else {
                    break;
                };
                self.rebase_sources(shift, table.blocks());
                moved = true;
            }
        }
        table.open_gate();
        moved
    }

    /// `source_pass` against the pool's clock: `GATE_ACK_TIMEOUT_MS`, or
    /// one look with no clock.
    #[optimize(size)]
    pub(in crate::project) fn source_pass_timed(&mut self) -> bool {
        self.source_pass(&mut deadline(self.clock, GATE_ACK_TIMEOUT_MS))
    }

    /// Whether the audio has `acked` a load's kill and no voice holds a
    /// source since, waiting `LOAD_DRAIN_TIMEOUT_MS` on the pool's clock
    /// (one look with no clock). The ack means a block began after the
    /// kill, so `sounding` isn't the block's before it. No reader: no audio
    /// to wait for.
    #[optimize(size)]
    pub(in crate::project) fn quiet_timed(&self, acked: impl Fn() -> bool) -> bool {
        let table = self.table();
        let mut within = deadline(self.clock, drain_ms(table));
        while table.has_reader() && !(acked() && table.sounding() == 0) {
            if !within() {
                return false;
            }
            core::hint::spin_loop();
        }
        true
    }

    /// A load's retirement (ADR 0087): every source out of the index, then
    /// each hole closed and each slot freed, waiting `LOAD_DRAIN_TIMEOUT_MS`
    /// on the pool's clock. True once the arena holds no source and every
    /// slot is free, so pass 2 gets what pass 1 planned for.
    #[optimize(size)]
    pub(in crate::project) fn sources_drain_timed(&mut self) -> bool {
        let mut within = deadline(self.clock, drain_ms(self.table()));
        for s in SourceId::ALL {
            self.source_free(s);
        }
        loop {
            self.source_pass(&mut within);
            self.drain_retired();
            if self.sources.owed == SourceSet::EMPTY
                && self
                    .sources
                    .slots
                    .iter()
                    .all(|s| matches!(s, SrcSlot::Empty))
            {
                return true;
            }
            if !within() {
                return false;
            }
            core::hint::spin_loop();
        }
    }

    /// Every source out of the index (NEW, a failed load): retired, and
    /// compacted at once unless one still sounds.
    #[optimize(size)]
    pub(in crate::project) fn sources_clear(&mut self) {
        for s in SourceId::ALL {
            self.source_free(s);
        }
        self.source_pass_timed();
    }

    /// The clock `source_pass_timed` waits by, in ms.
    #[optimize(size)]
    pub(in crate::project) fn set_clock(&mut self, now_ms: fn() -> u32) {
        self.clock = Some(now_ms);
    }

    /// A drained slot whose source no voice held since its row emptied
    /// is free again: a held note-on never finds its id reused. An owed
    /// stream row (`source_commit_streamed`'s undo) is freed too.
    #[optimize(size)]
    fn drain_retired(&mut self) {
        let table = self.table();
        let (reader, blocks) = (table.has_reader(), table.blocks());
        let sounding = table.sounding();
        let streams = self.arena.streams();
        let Sources { slots, owed, .. } = &mut self.sources;
        for s in SourceId::ALL {
            let slot = &mut slots[s.index()];
            let drained = matches!(*slot, SrcSlot::Draining { since }
                if !reader || blocks.wrapping_sub(since) >= 2 && sounding & s.bit() == 0);
            if !drained && !owed.contains(s) {
                continue;
            }
            // ADR 0087's retire: a drained source was retired, its
            // hole closed under an acked gate that moved it, its table row
            // emptied two blocks ago and no voice held it since, so the
            // audio holds nothing of its row; an owed row's pool row was
            // never published. A card read in flight holds it (private #597): left,
            // and freed on a later pass.
            let freed = match streams.filter(|_| cfg!(feature = "tape")) {
                // SAFETY: the retire above: the audio holds nothing of `s`'s row.
                Some(reg) => unsafe { reg.clear(s) },
                None => true,
            };
            if freed {
                if drained {
                    *slot = SrcSlot::Empty;
                }
                *owed = owed.without(s);
            }
        }
    }

    /// The index and the rows after `source_compact` closed the hole at
    /// `from`: its retired slot empties, every source above moves down.
    /// Under the closed gate.
    #[optimize(size)]
    fn rebase_sources(&mut self, Shift { from, by }: Shift, since: u32) {
        let table = self.table();
        for s in SourceId::ALL {
            let slot = &mut self.sources.slots[s.index()];
            let base = match slot {
                SrcSlot::Retired { offset } if *offset == from => {
                    *slot = SrcSlot::Draining { since };
                    table.clear(s);
                    continue;
                }
                SrcSlot::Live(e) if e.offset > from => {
                    e.offset -= by;
                    e.offset
                }
                SrcSlot::Retired { offset } if *offset > from => {
                    *offset -= by;
                    *offset
                }
                _ => continue,
            };
            table.rebase(s, base + SOURCE_HEAD as u32);
        }
    }

    #[optimize(size)]
    fn source_offset(&self, s: SourceId) -> Option<u32> {
        match self.sources.slots[s.index()] {
            SrcSlot::Live(e) => Some(e.offset),
            SrcSlot::Retired { offset } => Some(offset),
            _ => None,
        }
    }
}
