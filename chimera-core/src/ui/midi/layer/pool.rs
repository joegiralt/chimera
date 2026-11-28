// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Held, MapPool, SlotIx};
use crate::hw::MAX_PARTS;
use crate::midi_map::MapFull;
use crate::midi_map::ctl::{ControllerMap, FileBuf};
use crate::name::SoundName;
use crate::project::PartId;

impl MapPool {
    /// Part `p`'s map; an empty one on none.
    #[inline(always)]
    pub fn map(&self, p: PartId) -> &ControllerMap {
        match self.at[p.index()] {
            Some(i) => &self.maps[i.get()],
            None => &self.none,
        }
    }

    /// The file buffer a card read or write goes through.
    pub(in crate::ui) fn buf(&mut self) -> &mut FileBuf {
        &mut self.buf
    }

    /// The slot holding map `n`, read at `saves`.
    pub(super) fn holding(&self, n: SoundName, saves: u8) -> Option<SlotIx> {
        (0..MAX_PARTS)
            .find(|&i| self.held[i].is_some_and(|h| h.name == n && h.saves == saves))
            .map(|i| SlotIx(i as u8))
    }

    /// Whether a Part other than `p` plays slot `i`.
    fn shared(&self, i: usize, p: PartId) -> bool {
        PartId::ALL
            .iter()
            .any(|&q| q != p && self.at[q.index()] == Some(SlotIx(i as u8)))
    }

    /// A slot Part `p` may read a map into: its own unless another Part
    /// shares it, else one no Part plays, a clean one first. Six slots for
    /// six Parts: there is always one. Plain loops: a closure's instance is
    /// one the outliner can leave in bank 1 (ADR 0175).
    pub(super) fn free_for(&self, p: PartId) -> SlotIx {
        let mut any = p.index();
        let mut found = false;
        let mut i = 0;
        while i < MAX_PARTS {
            if !self.shared(i, p) {
                let dirty = matches!(self.held[i], Some(Held { dirty: true, .. }));
                if !dirty {
                    return SlotIx(i as u8);
                }
                if !found {
                    (any, found) = (i, true);
                }
            }
            i += 1;
        }
        // At most five other Parts: a slot none of them plays is there.
        debug_assert!(found, "a slot for Part {}", p.index());
        SlotIx(any as u8)
    }

    /// The slot whose card copy is behind, if any.
    pub(super) fn dirty(&self) -> Option<(usize, SoundName)> {
        (0..MAX_PARTS).find_map(|i| match self.held[i] {
            Some(h) if h.dirty => Some((i, h.name)),
            _ => None,
        })
    }

    /// The Parts on slot `k`, a bit a Part.
    pub(super) fn on(&self, k: SlotIx) -> u8 {
        PartId::ALL
            .iter()
            .filter(|q| self.at[q.index()] == Some(k))
            .fold(0, |b, q| b | 1 << q.index())
    }

    /// Part `p`'s map edited by `f` in place (`true`: it changed), marked
    /// for the card: the Parts on it, a bit a Part. No map: none.
    pub(super) fn edit(
        &mut self,
        p: PartId,
        f: impl FnOnce(&mut ControllerMap) -> Result<bool, MapFull>,
    ) -> Result<u8, MapFull> {
        let Some(i) = self.at[p.index()] else {
            return Ok(0);
        };
        if !f(&mut self.maps[i.get()])? {
            return Ok(0);
        }
        if let Some(h) = &mut self.held[i.get()] {
            h.dirty = true;
        }
        Ok(self.on(i))
    }
}
