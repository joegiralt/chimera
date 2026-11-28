// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt::{self, Write};

use super::super::EdAddr;
use super::super::addr::EdBlock;
use super::super::value::{block, line, reading};
use super::slots::block_at;
use super::{Again, Bits, Copy, Pass};
use crate::dsp::rev::sync::FoldState;
use crate::ui::UiState;
use crate::ui::cell_text::CellOwn;

/// The `val` lines of what differs from `c`, all of them unless `same`
/// (the values and their texts' context as last reported); the copy is
/// brought up to date on `Commit`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.values"))]
pub(super) fn values(
    ui: &UiState,
    own: &CellOwn,
    delay: FoldState,
    c: Copy<'_>,
    same: bool,
    pass: Pass,
    w: &mut dyn Write,
) -> fmt::Result {
    walk(ui, own, delay, c, |_, moved| moved || !same, pass, w)
}

/// As `values`, with every value of `again`'s blocks answered whatever
/// its bits: its texts moved under them.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.since.values_but")
)]
pub(super) fn values_but(
    ui: &UiState,
    own: &CellOwn,
    delay: FoldState,
    c: Copy<'_>,
    again: Again,
    pass: Pass,
    w: &mut dyn Write,
) -> fmt::Result {
    walk(
        ui,
        own,
        delay,
        c,
        |at, moved| moved || again.has(at),
        pass,
        w,
    )
}

/// Each listed value of `c`'s schema, answered where `say(block, moved)`;
/// the delay's note read at the answer's fold `delay` (private #1059).
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.walk"))]
fn walk(
    ui: &UiState,
    own: &CellOwn,
    delay: FoldState,
    c: Copy<'_>,
    say: impl Fn(EdBlock, bool) -> bool,
    pass: Pass,
    w: &mut dyn Write,
) -> fmt::Result {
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
            let now = Bits(blk.get(id).to_bits());
            if c.described.has_slot(slot + i)
                && let Some(last) = c.last.get_mut(slot + i)
                && say(at, *last != now)
            {
                if let Pass::Commit = pass {
                    *last = now;
                }
                if let Some(a) = EdAddr::new(at, id)
                    && let Some((norm, stored, text)) = reading(a, ui, own, delay)
                {
                    line(a, norm, stored, text.as_str(), w)?;
                }
            }
            i += 1;
        }
        slot += width;
    }
    Ok(())
}
