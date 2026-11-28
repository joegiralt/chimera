// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::gauge::{UNIT_GAP, split_unit};
use super::minis::{MiniGlyph, place};
use crate::block::Motion;
use crate::dsp::clampf;
use crate::ui::draw;
use crate::ui::theme;
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

/// How a cell reads (spec § UI). The discriminants pack into the Cells
/// region's key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Look {
    Live = 0,
    /// A route knob with no route: a dash where the value goes, no bar.
    Absent = 1,
    /// Fixed or inapplicable: label and value in MID, no bar.
    Dimmed = 2,
}

/// One cell of the 3×2 grid.
pub struct Cell<'a> {
    pub label: &'a str,
    /// Formatted value.
    pub text: &'a str,
    /// Animated 0..1 value for the bar.
    pub value: f32,
    pub fmt: crate::block::ValFmt,
    /// The focused slot: accent label and bar.
    pub active: bool,
    /// Summed mod amount (−1..1) when the param is a mod destination.
    pub mod_amount: Option<f32>,
    pub look: Look,
    /// How the param moves (ADR 0112), when it is one: a continuous one
    /// shows a bar even with a discrete readout (FDBK, FINE), a stepped one
    /// only its value (PITCH, CRSE, ORBIT's CHANCE). Without one (a page's
    /// own cells), by its readout.
    pub motion: Option<Motion>,
    /// Drawn in place of the value text and bar.
    pub mini: Option<MiniGlyph>,
}

/// Draw cell `i` (knob order a–f, 3×2) with its label baseline `top + row·36`,
/// its lines and faces at `size` (ADR 0154). `None` is an empty slot: a dim
/// dash. Returns the value's advance (0 with none).
pub fn cell<D>(d: &mut D, i: usize, top: i32, cell: Option<&Cell>, size: theme::TextSize) -> i32
where
    D: DrawTarget<Color = Rgb565>,
{
    let x = theme::MARGIN_X + (i % 3) as i32 * theme::CELL_COL_W;
    let y = top + (i / 3) as i32 * theme::CELL_ROW_H;
    let Some(c) = cell else {
        draw::fill_rect(d, x, y - 3, 8, 1, theme::FAINT);
        return 0;
    };
    let lines = theme::cell_lines(size);
    let (label_slot, value_slot) = cell_slots(x, y, lines);
    let dim = c.look == Look::Dimmed;
    let label_color = if c.active && !dim {
        theme::ACCENT
    } else {
        theme::MID
    };
    draw::text_fit(
        d,
        theme::Face::Label,
        size,
        c.label,
        x,
        y + lines.label,
        label_color,
        theme::LABEL_TRACKING,
        label_slot,
    );
    if c.look == Look::Absent {
        draw::fill_rect(d, x, y + lines.value - 5, 12, 2, theme::INK2);
        return 0;
    }
    let value_color = match (dim, c.active) {
        (true, _) => theme::MID,
        (false, true) => theme::INK,
        (false, false) => theme::INK2,
    };
    if let Some(MiniGlyph::Place { post }) = c.mini {
        return place(d, x, y + lines.value - 4, post);
    }
    let advance = cell_value(d, c.text, x, y + lines.value, value_color, value_slot, size);
    let bar = c.motion.map_or(!c.fmt.is_discrete(), |m| m.is_continuous());
    if bar && !dim {
        let fill = if c.active {
            theme::ACCENT
        } else {
            theme::BAR_REST
        };
        draw::bar(
            d,
            x,
            y + lines.bar,
            theme::CELL_BAR_W,
            theme::CELL_BAR_H,
            c.value,
            c.fmt.is_bipolar(),
            theme::FAINT,
            fill,
        );
    }
    if let Some(m) = c.mod_amount.filter(|_| !dim) {
        let mid = x + theme::CELL_BAR_W / 2;
        let len = (clampf(m, -1.0, 1.0) * (theme::CELL_BAR_W / 2) as f32) as i32;
        let (x0, x1) = if len >= 0 {
            (mid, mid + len)
        } else {
            (mid + len, mid)
        };
        draw::fill_rect(d, mid, y + lines.modl - 1, 1, 3, theme::MID);
        draw::fill_rect(d, x0, y + lines.modl, (x1 - x0).max(1), 1, theme::INK2);
    }
    advance
}

/// A cell's value from `x` on baseline `y`. LARGE: whole in the large
/// face where it fits; else its number large and its unit in NORMAL's
/// value face beside it, as the focus value sets them (`3.54` large,
/// `kHz` small); else whole in NORMAL's (ADR 0154). Returns the advance.
fn cell_value<D>(
    d: &mut D,
    text: &str,
    x: i32,
    y: i32,
    color: Rgb565,
    slot: draw::Slot,
    size: theme::TextSize,
) -> i32
where
    D: DrawTarget<Color = Rgb565>,
{
    use theme::{Face, TextSize};
    let room = slot.right - x;
    let whole = theme::fit(size, room, |z| {
        draw::text_width(theme::font(Face::Value, z), text, 0)
    });
    let (number, unit) = split_unit(text);
    let unit_w = draw::text_width(&theme::FONT_VALUE, unit, 0) + UNIT_GAP;
    let split = whole == TextSize::Normal
        && !unit.is_empty()
        && theme::fit(size, room - unit_w, |z| {
            draw::text_width(theme::font(Face::Value, z), number, 0)
        }) == TextSize::Large;
    if !split {
        // Tracked by 0: the same glyphs, and the marks (RING's "3 › P3").
        return draw::text_fit(d, Face::Value, whole, text, x, y, color, 0, slot);
    }
    let head = draw::text_fit(
        d,
        Face::Value,
        TextSize::Large,
        number,
        x,
        y,
        color,
        0,
        slot,
    );
    head + UNIT_GAP + draw::text(d, &theme::FONT_VALUE, unit, x + head + UNIT_GAP, y, color)
}

/// A cell's label and value slots, the cell at `x` with its row's label
/// baseline at `y`: a column less a 4 px gutter wide; the label from the
/// row's top to its baseline, the value from there to the bar.
pub fn cell_slots(x: i32, y: i32, lines: theme::CellLines) -> (draw::Slot, draw::Slot) {
    let right = x + theme::CELL_COL_W - 4;
    let split = y + lines.label + 1;
    let label = draw::Slot {
        left: x,
        top: y - (theme::CELL_LABEL_Y - theme::VIZ_BAND_BOTTOM),
        right,
        bottom: split,
    };
    let value = draw::Slot {
        left: x,
        top: split,
        right,
        bottom: y + lines.bar,
    };
    (label, value)
}
