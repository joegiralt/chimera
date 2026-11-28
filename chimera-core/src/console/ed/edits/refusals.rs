// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::mem::MaybeUninit;

use super::super::EdAddr;
use super::{COUNT, MATRIX_FULL, MORE_MAX, REFUSED, Refusals, Refused};
use crate::project::Line;
use crate::project::PartId;

impl Refusals {
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.edits.refusals_new")
    )]
    pub(crate) const fn new() -> Refusals {
        Refusals {
            items: [MaybeUninit::uninit(); REFUSED],
            len: 0,
        }
    }

    /// The items listed.
    #[inline(always)]
    pub(super) fn count(&self) -> usize {
        usize::from(self.len & COUNT)
    }

    /// The refusals no line says.
    #[inline(always)]
    pub(super) fn more(&self) -> u8 {
        self.len >> 3
    }

    /// One more unsaid, `MORE_MAX` at most.
    #[inline(always)]
    fn add_more(&mut self) {
        if self.more() < MORE_MAX {
            self.len += 1 << 3;
        }
    }

    /// `addr` on `part` refused for `why` (`route`: a full matrix's): an
    /// address already listed takes the words; a full matrix after the
    /// Part's first is counted; else listed, the oldest dropped (and
    /// counted) when full. Built for speed: from minsize code the machine
    /// outliner shares the address compare with bank 1's `Option<ParamAddr>`
    /// compares, an outline in bank 1 (ADR 0175).
    #[optimize(speed)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.edits.refusals_push")
    )]
    pub(super) fn push(&mut self, part: PartId, addr: EdAddr, why: Line, route: bool) {
        let mut i = 0;
        while i < self.count() {
            // SAFETY: `push` writes every item below the count before
            // raising it.
            let r = unsafe { self.items[i].assume_init_mut() };
            if r.part == part && r.addr == addr {
                r.why = why;
                return;
            }
            if route && r.part == part && r.why.as_str() == MATRIX_FULL.get() {
                self.add_more();
                return;
            }
            i += 1;
        }
        let mut at = self.count();
        if at == REFUSED {
            self.add_more();
            let mut i = 1;
            while i < REFUSED {
                self.items[i - 1] = self.items[i];
                i += 1;
            }
            at = REFUSED - 1;
        }
        self.items[at] = MaybeUninit::new(Refused { part, addr, why });
        self.len = self.len & !COUNT | (at + 1) as u8;
    }

    /// Said, or no longer the followed Part's: none left.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.edits.refusals_clear")
    )]
    pub(crate) fn clear(&mut self) {
        self.len = 0;
    }
}
