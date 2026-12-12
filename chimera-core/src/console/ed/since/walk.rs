// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt::{self, Write};

use super::super::EdAddr;
use super::super::value::{block, dimmed, line, reading};
use super::clients::Slot;
use super::clock::Again;
use super::slots::block_at;
use super::{Bits, Copy, Pass};
use crate::dsp::rev::sync::FoldState;
use crate::ui::UiState;
use crate::ui::cell_text::CellOwn;

/// Which values a section says beside those that moved or weren't told.
#[derive(Clone, Copy)]
pub(super) enum Say {
    /// Those alone.
    Moved,
    /// Those of `Again`'s blocks too: their texts moved under them.
    Again(Again),
    /// Every one: the section's texts moved, or it is owed. `Again`'s
    /// texts moved for every client, the rest for this one.
    All(Option<Again>),
}

impl Say {
    /// Every value unless `same`.
    #[inline(always)]
    pub(super) const fn texts(same: bool) -> Say {
        if same { Say::Moved } else { Say::All(None) }
    }
}

/// The `val` lines of what differs from `c` or its client wasn't told, and
/// of what `say` adds; the copy is brought up to date on `Commit`, and what
/// moved is the other client's to hear. The delay's note read at the
/// answer's fold `delay` (private #1059).
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.values"))]
pub(super) fn values(
    ui: &UiState,
    own: &CellOwn,
    delay: FoldState,
    mut c: Copy<'_>,
    say: Say,
    pass: Pass,
    w: &mut dyn Write,
) -> fmt::Result {
    if let Pass::Beside = pass {
        return Ok(());
    }
    // The refused choice the box dims, once: a slot's bits fold its code
    // into the stored value's while it shows there, so a hold that comes
    // or goes is told, and so is a stored value moving under it.
    let shown = ui.held_choice();
    let (mut slot, mut b) = (0usize, 0);
    while let Some(at) = block_at(c.schema, b) {
        b += 1;
        let width = at.width();
        let Some(blk) = block(ui, at) else {
            let mut i = 0;
            while matches!(pass, Pass::Commit) && i < width {
                if let Some(last) = c.last.get_mut(slot + i) {
                    *last = Bits::ABSENT;
                }
                i += 1;
            }
            slot += width;
            continue;
        };
        let mut i = 0;
        while let Some(id) = at.id_at(i) {
            let addr = EdAddr::new(at, id);
            let now = match addr.and_then(|cell| dimmed(shown, ui, cell)) {
                Some(dim) => Bits::held(blk.get(id), dim.held.code()),
                None => Bits(blk.get(id).to_bits()),
            };
            if c.described.has_slot(slot + i)
                && let Some(last) = c.last.get_mut(slot + i)
            {
                let moved = *last != now
                    || match say {
                        Say::Again(again) | Say::All(Some(again)) => again.has(at),
                        Say::Moved | Say::All(None) => false,
                    };
                if !(moved || matches!(say, Say::All(_)) || c.unsaid.owes(Slot(slot + i))) {
                    i += 1;
                    continue;
                }
                if let Pass::Commit = pass {
                    *last = now;
                    c.unsaid.said(Slot(slot + i), moved);
                }
                if let Some(addr) = addr
                    && let Some(read) = reading(addr, ui, own, delay, shown)
                {
                    line(addr, &read, w)?;
                }
            }
            i += 1;
        }
        slot += width;
    }
    Ok(())
}
