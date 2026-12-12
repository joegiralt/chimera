// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Direction A shared components (UI refresh spec § Shared components):
//! header, focus band, cells. The map lives in `dungeon_map`.

use core::fmt::Write;

use crate::ui::fmt::FmtBuf;

mod band;
mod cells;
mod figures;
mod gauge;
mod minis;
mod title;

pub use band::{GLYPH_GAP, TAPE_GAP, focus_band, focus_label_slot, status_font, viz_status};
pub use cells::{Cell, Look, cell, cell_slots};
pub use figures::staff_row;
#[cfg(any(test, feature = "test-support"))]
pub use gauge::glyph_box;
pub use gauge::{
    GAUGE_GAP, Layout, UNIT_GAP, big_width, draw_gauge, fit_gauge, gauge_left, gauge_rect, layout,
    split_unit,
};
pub use minis::{MiniGlyph, SCOPE_HALF, SCOPE_N, VA_MIX_N};
pub use title::{
    Head, HeaderStatus, HeaderText, PartDots, header, header_dots, header_fits, header_text,
    title_to,
};

/// `s` in upper case (names are stored mixed case: "Filter", "4opFM").
pub fn upper(s: &str) -> FmtBuf {
    let mut buf = FmtBuf::new();
    for ch in s.chars() {
        let _ = buf.write_char(ch.to_ascii_uppercase());
    }
    buf
}
