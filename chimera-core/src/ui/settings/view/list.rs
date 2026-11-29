// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

use super::super::tree::{Kind, Row};
use super::{
    BAR_H, BAR_R, Bar, Col, FULL, LIST_TOP, MANAGE_CMDS, MANAGE_LIST, MANAGE_RULE_X, NOTE_BASELINE,
    PART_LIST_TOP, PART_ROWS, ROW_BASELINE, ROW_H, UPPER_BASELINE, VISIBLE_ROWS,
};
use crate::ui::draw;
use crate::ui::theme;
use crate::ui::theme::{Face, TextSize};

/// How a row reads: `Dimmed` doesn't apply now, `Later` isn't built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowLook {
    Normal,
    Dimmed,
    Later,
}

impl RowLook {
    pub fn of(kind: Kind) -> Self {
        match kind {
            Kind::Later(_) => RowLook::Later,
            Kind::List(_) | Kind::Leaf(_) | Kind::Screen(_) | Kind::Act(_) => RowLook::Normal,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ListRow<'a> {
    pub label: &'a str,
    /// EDIT opens more: a `›` when there's no note.
    pub opens: bool,
    /// A value or status on the right (`● LOADED`, `SLOT 03`).
    pub note: Option<&'a str>,
    pub look: RowLook,
}

impl ListRow<'static> {
    /// A tree row as its list shows it.
    pub fn of(r: &'static Row) -> Self {
        ListRow {
            label: r.label,
            opens: matches!(r.kind, Kind::List(_) | Kind::Leaf(_) | Kind::Screen(_)),
            note: None,
            look: RowLook::of(r.kind),
        }
    }
}

/// `rows` from `first`, the bar on `bar`; a scrollbar when they overflow.
pub fn draw_list<D: DrawTarget<Color = Rgb565>>(
    d: &mut D,
    rows: &[ListRow<'_>],
    bar: usize,
    first: usize,
    size: TextSize,
) {
    draw_rows(d, rows.len(), bar, first, size, |i, f| f(rows[i]));
}

/// `draw_list` under the PART strip.
pub(super) fn draw_part_list<D: DrawTarget<Color = Rgb565>>(
    d: &mut D,
    len: usize,
    bar: usize,
    first: usize,
    size: TextSize,
    row: impl FnMut(usize, &mut dyn FnMut(ListRow<'_>)),
) {
    let c = Col { size, ..FULL };
    draw_col::<PART_ROWS, _>(d, &c, PART_LIST_TOP, len, bar, first, Bar::Keyed, row);
}

/// MANAGE PROJECTS: `rows` on the left from `first`, the bar on `bar`;
/// the bar's project's commands on the right, `cmd` keyed when they have
/// the keys.
pub fn draw_manage<D: DrawTarget<Color = Rgb565>>(
    d: &mut D,
    rows: &[ListRow<'_>],
    bar: usize,
    first: usize,
    cmds: &[ListRow<'_>],
    cmd: Option<u8>,
) {
    draw_manage_rows(d, rows.len(), bar, first, |i, f| f(rows[i]), cmds, cmd);
}

pub(super) fn draw_manage_rows<D: DrawTarget<Color = Rgb565>>(
    d: &mut D,
    len: usize,
    bar: usize,
    first: usize,
    row: impl FnMut(usize, &mut dyn FnMut(ListRow<'_>)),
    cmds: &[ListRow<'_>],
    cmd: Option<u8>,
) {
    let held = if cmd.is_some() { Bar::Held } else { Bar::Keyed };
    draw_col::<VISIBLE_ROWS, _>(d, &MANAGE_LIST, LIST_TOP, len, bar, first, held, row);
    let h = VISIBLE_ROWS as i32 * ROW_H - 4;
    draw::fill_rect(d, MANAGE_RULE_X, LIST_TOP, 1, h, theme::FAINT);
    let on = cmd.map_or(usize::MAX, usize::from);
    draw_col::<VISIBLE_ROWS, _>(
        d,
        &MANAGE_CMDS,
        LIST_TOP,
        cmds.len(),
        on,
        0,
        Bar::Keyed,
        |i, f| f(cmds[i]),
    );
}

/// `len` rows, each lent by `row` to the draw, from `first`.
pub fn draw_rows<D: DrawTarget<Color = Rgb565>>(
    d: &mut D,
    len: usize,
    bar: usize,
    first: usize,
    size: TextSize,
    row: impl FnMut(usize, &mut dyn FnMut(ListRow<'_>)),
) {
    let c = Col { size, ..FULL };
    draw_col::<VISIBLE_ROWS, _>(d, &c, LIST_TOP, len, bar, first, Bar::Keyed, row);
}

#[expect(
    clippy::too_many_arguments,
    reason = "a draw call: the target, the place, the size and the style, as the other draw helpers take them"
)]
pub(super) fn draw_col<const N: usize, D: DrawTarget<Color = Rgb565>>(
    d: &mut D,
    c: &Col,
    top: i32,
    len: usize,
    bar: usize,
    first: usize,
    on: Bar,
    mut row: impl FnMut(usize, &mut dyn FnMut(ListRow<'_>)),
) {
    let n = N;
    for i in (first..len).take(n) {
        let y = top + (i - first) as i32 * ROW_H;
        let b = if i == bar { on } else { Bar::Off };
        row(i, &mut |r| draw_row(d, c, &r, y, b));
    }
    if len > n {
        let h = n as i32 * ROW_H - 4;
        draw::fill_rect(d, c.scroll, top, 2, h, theme::FAINT);
        let thumb = (h * n as i32 / len as i32).max(8);
        let max_first = len - n;
        let y = top + (h - thumb) * first.min(max_first) as i32 / max_first as i32;
        draw::fill_rect(d, c.scroll, y, 2, thumb, theme::MID);
    }
}

fn draw_row<D: DrawTarget<Color = Rgb565>>(d: &mut D, c: &Col, r: &ListRow<'_>, y: i32, b: Bar) {
    let on = b != Bar::Off;
    if on {
        let (l, rt) = c.bar;
        draw::round_rect(d, l, y, rt - l, BAR_H, BAR_R, theme::ACCENT_SOFT);
    }
    if b == Bar::Keyed {
        draw::fill_rect(d, c.tick, y + 4, 2, BAR_H - 8, theme::ACCENT);
    }
    let live = r.look == RowLook::Normal;
    let (label, side) = match (live, on) {
        (true, true) => (theme::ACCENT, theme::ACCENT),
        (true, false) => (theme::INK, theme::MID),
        (false, true) => (theme::MID, theme::MID),
        (false, false) => (theme::BAR_REST, theme::BAR_REST),
    };
    let note = match r.look {
        RowLook::Later => Some("LATER"),
        _ => r.note,
    };
    let below = c.note_below && note.is_some();
    // LARGE (ADR 0154): the whole column in the large faces, a pixel lower;
    // a label too long is cut with an ellipsis, never set smaller.
    let size = if below { TextSize::Normal } else { c.size };
    let large = size == TextSize::Large;
    let base = y + if below { UPPER_BASELINE } else { ROW_BASELINE } + i32::from(large);
    let t = theme::LABEL_TRACKING;
    let note_font = theme::font(Face::Label, size);
    let beside = match note {
        Some(n) if !below => draw::text_width(note_font, n, t) + 4,
        _ => 0,
    };
    if large {
        let slot = draw::Slot {
            left: c.text,
            top: y,
            right: c.right - beside,
            bottom: y + BAR_H,
        };
        let font = theme::font(Face::Value, size);
        draw::text_cut(d, font, r.label, c.text, base, label, t, slot);
    } else {
        let shown = fit(c, r.label, c.right - c.text - beside);
        draw::text_tracked(d, c.font, shown, c.text, base, label, t);
    }
    let small = |d: &mut D, font, s: &str, x, y, color| {
        draw::text_right(d, font, s, x, y, color, t);
    };
    match note {
        Some(n) if below => {
            draw::text(d, &theme::FONT_LABEL, n, c.text, y + NOTE_BASELINE, side);
        }
        Some(n) => small(d, note_font, n, c.right, base - 1, side),
        None if r.opens => {
            let color = if on && live {
                theme::ACCENT
            } else {
                theme::BAR_REST
            };
            small(d, &theme::FONT_LABEL, "›", c.right, base - 1, color)
        }
        None => {}
    }
}

/// `s` cut to `w` px at a character; short enough, it isn't measured.
fn fit<'s>(c: &Col, s: &'s str, w: i32) -> &'s str {
    if s.len() as i32 * c.max_glyph <= w {
        return s;
    }
    let mut end = s.len();
    while end > 0 && draw::text_width(c.font, &s[..end], theme::LABEL_TRACKING) > w {
        end -= 1;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
    }
    &s[..end]
}

/// The first row shown: `prev_first` while the bar stays on screen, else
/// just enough scroll to show it.
pub fn first_visible(bar: usize, len: usize, prev_first: usize) -> usize {
    first_visible_of(bar, len, prev_first, VISIBLE_ROWS)
}

/// `first_visible` for a list showing `rows` at once.
pub fn first_visible_of(bar: usize, len: usize, prev_first: usize, rows: usize) -> usize {
    prev_first
        .min(len.saturating_sub(rows))
        .min(bar)
        .max((bar + 1).saturating_sub(rows))
}
