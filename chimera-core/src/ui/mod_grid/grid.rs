// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt::Write;

use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

use super::labels::{
    ARROW_GAP, block_tag, fmt_amount, fmt_readout_dest, fmt_route_effect, fmt_stats, header,
};
use super::state::{X_NOT, X_REACH};
use super::{
    AMOUNT_Y, CELL_INSET, Col, GRID_COL_W, GRID_NAME_Y, GRID_ROW0_Y, GRID_TAG_Y, GRID_X, HINT_Y,
    MatrixState, READOUT_Y, RowSource, STATS_Y, cell_h, row_h, text_dy,
};
use crate::modulation::FixedCol;
use crate::ui::draw;
use crate::ui::fmt::FmtBuf;
use crate::ui::hint::{self, Hint};
use crate::ui::theme;

/// Top-left of the cell box at (visible column `ci`, visible row `vi`) in
/// a grid of `rows`.
pub fn cell_origin(ci: usize, vi: usize, rows: usize) -> (i32, i32) {
    (
        GRID_X + ci as i32 * GRID_COL_W + CELL_INSET,
        GRID_ROW0_Y + vi as i32 * row_h(rows) + (row_h(rows) - cell_h(rows)) / 2,
    )
}

/// Cell box width.
pub const CELL_W: i32 = GRID_COL_W - 2 * CELL_INSET;

/// Centre of the cell at (visible column `ci`, visible row `vi`).
pub fn cell_center(ci: usize, vi: usize, rows: usize) -> (i32, i32) {
    let (x, y) = cell_origin(ci, vi, rows);
    (x + CELL_W / 2, y + cell_h(rows) / 2)
}

/// The amount grid: sources down (on ALGO, then OP5 and OP6, whose cells
/// outside the fixed four are X cells), primed destinations across. A route's
/// cell is lit and prints its amount (`+60`, `-30`, `0` in the rest grey);
/// an absent route is an empty outline. The cursor's cell is outlined in
/// the accent and prints `sel_amount`, the lerped amount. A column in
/// `inert` (`inert_dests`) reads as a dimmed cell does: its name and
/// amounts in MID, its routes unlit.
pub fn draw_grid<D>(d: &mut D, state: &MatrixState, sel_amount: i8, inert: u32)
where
    D: DrawTarget<Color = Rgb565>,
{
    let cols = state.visible_cols();
    let col_x = |ci: usize| GRID_X + ci as i32 * GRID_COL_W + GRID_COL_W / 2;
    for ci in 0..cols {
        let di = ci + state.scroll_x;
        let Some(dest) = state.col_dest(di) else {
            break;
        };
        let name_color = if di == state.sel_col && inert & (1 << di) == 0 {
            theme::INK
        } else {
            theme::MID
        };
        let x = col_x(ci);
        draw::text_center(
            d,
            &theme::FONT_LABEL,
            block_tag(dest.addr.block),
            x,
            GRID_TAG_Y,
            theme::MID,
            0,
        );
        let name = match state.col(di) {
            Col::Fixed(f) => f.tag(),
            Col::Reg(_) => header(&dest, state.ctx()),
        };
        draw::text_center(d, &theme::FONT_LABEL, name, x, GRID_NAME_Y, name_color, 0);
    }
    if state.scroll_x > 0 {
        draw::text(
            d,
            &theme::FONT_LABEL,
            "<",
            theme::MARGIN_X,
            GRID_NAME_Y,
            theme::MID,
        );
    }
    if state.num_cols() > state.scroll_x + cols {
        // On the tag row, in the right margin: tags are <= 3 chars
        // (`block_tag`), so the last column's never reaches it, unlike a
        // name (private issue #15).
        draw::text(
            d,
            &theme::FONT_LABEL,
            ">",
            theme::SCREEN_W - 8,
            GRID_TAG_Y,
            theme::MID,
        );
    }
    let rows = state.rows();
    for row in 0..rows {
        let src = state.row_source(row);
        let si = src.index();
        let (_, y) = cell_origin(0, row, rows);
        let name = match src {
            RowSource::Mod(_) => state.sources[si].map_or("?", |s| s.name),
            RowSource::Tap(t) => t.tag(),
        };
        let color = if row == state.sel_row {
            theme::INK
        } else {
            theme::MID
        };
        draw::text(
            d,
            &theme::FONT_LABEL_BOLD,
            name,
            theme::MARGIN_X,
            y + text_dy(rows),
            color,
        );
        for ci in 0..cols {
            let di = ci + state.scroll_x;
            if di >= state.num_cols() {
                break;
            }
            let selected = row == state.sel_row && di == state.sel_col;
            if state.is_x(row, di) {
                draw_x_cell(d, ci, row, rows, selected);
                continue;
            }
            let amount = if selected {
                sel_amount
            } else {
                state.amount(si, di)
            };
            draw_cell(
                d,
                (ci, row, rows),
                state.is_present(si, di).then_some(amount),
                selected,
                inert & (1 << di) != 0,
            );
        }
    }
}

/// An X cell: its mark alone, outlined in the accent under the cursor.
fn draw_x_cell<D>(d: &mut D, ci: usize, vi: usize, rows: usize, selected: bool)
where
    D: DrawTarget<Color = Rgb565>,
{
    let (x, y) = cell_origin(ci, vi, rows);
    if selected {
        draw::round_outline(d, x, y, CELL_W, cell_h(rows), 0, theme::ACCENT);
    }
    let (cx, cy) = cell_center(ci, vi, rows);
    draw::x_mark(d, cx, cy);
}

/// One cell at (visible column, visible row, rows): an outline (the
/// accent under the cursor); a route fills it and prints its amount,
/// unlit in MID when `inert`.
fn draw_cell<D>(
    d: &mut D,
    (ci, vi, rows): (usize, usize, usize),
    route: Option<i8>,
    selected: bool,
    inert: bool,
) where
    D: DrawTarget<Color = Rgb565>,
{
    let (x, y) = cell_origin(ci, vi, rows);
    let cell_h = cell_h(rows);
    let edge = if selected {
        theme::ACCENT
    } else {
        theme::FAINT
    };
    draw::round_outline(d, x, y, CELL_W, cell_h, 0, edge);
    let Some(amount) = route else { return };
    let text = if inert {
        theme::MID
    } else if amount == 0 {
        theme::BAR_REST
    } else {
        draw::fill_rect(d, x + 1, y + 1, CELL_W - 2, cell_h - 2, theme::ACCENT_SOFT);
        theme::ACCENT
    };
    let mut buf = FmtBuf::new();
    fmt_amount(&mut buf, amount);
    draw::text_center(
        d,
        &theme::FONT_LABEL_BOLD,
        buf.as_str(),
        x + CELL_W / 2,
        y + text_dy(rows),
        text,
        0,
    );
}

/// The band under the grid: the cursor's route by full names (`ENV 3 →
/// FILTER CUTOFF`), then its lerped amount and effect (`+42 = +3.3 oct`,
/// `--` with no route; in MID and tagged `INERT` on an `inert` column), its
/// gesture `hint` (`MatrixState::hint`, or none with HINTS off) and the
/// route count. `NO DESTINATIONS` without one.
pub fn draw_readout<D>(d: &mut D, state: &MatrixState, sel_amount: i8, inert: u32, hint: Hint)
where
    D: DrawTarget<Color = Rgb565>,
{
    let dest = state.col_dest(state.sel_col);
    let si = state.sel_source();
    let src = match state.row_source(state.sel_row) {
        RowSource::Mod(i) => crate::modulation::ModSource::ALL
            .get(i)
            .filter(|_| i < state.num_sources)
            .map(|s| s.name()),
        RowSource::Tap(t) => Some(t.name()),
    };
    let label = |d: &mut D, s: &str, x: i32, color| {
        x + draw::text_tracked(
            d,
            &theme::FONT_LABEL,
            s,
            x,
            READOUT_Y,
            color,
            theme::LABEL_TRACKING,
        )
    };
    match (src, dest) {
        // An X cell names what its tap reaches, not the column it sits in.
        (Some(src), Some(_)) if state.is_x(state.sel_row, state.sel_col) => {
            let x = label(d, src, theme::MARGIN_X, theme::ACCENT) + ARROW_GAP;
            let x = x + draw::arrow(d, x, READOUT_Y, theme::ACCENT) + ARROW_GAP;
            label(d, X_REACH, x, theme::ACCENT);
            draw::text_tracked(
                d,
                &theme::FONT_LABEL,
                X_NOT,
                theme::MARGIN_X,
                AMOUNT_Y,
                theme::MID,
                theme::LABEL_TRACKING,
            );
        }
        (Some(src), Some(dest)) => {
            let x = label(d, src, theme::MARGIN_X, theme::ACCENT) + ARROW_GAP;
            let x = x + draw::arrow(d, x, READOUT_Y, theme::ACCENT) + ARROW_GAP;
            let mut name = FmtBuf::new();
            fmt_readout_dest(&mut name, src, &dest, state.ctx());
            label(d, name.as_str(), x, theme::ACCENT);
            let mut effect = FmtBuf::new();
            let dead = inert & (1 << state.sel_col) != 0;
            let color = match dest.addr.spec() {
                Some(spec) if state.is_present(si, state.sel_col) => {
                    fmt_route_effect(&mut effect, spec, sel_amount);
                    if dead { theme::MID } else { theme::INK }
                }
                _ => {
                    let _ = effect.write_str("--");
                    theme::MID
                }
            };
            draw::text(
                d,
                &theme::FONT_VALUE,
                effect.as_str(),
                theme::MARGIN_X,
                AMOUNT_Y,
                color,
            );
            if dead {
                let w = draw::text_width(&theme::FONT_VALUE, effect.as_str(), 0);
                draw::text_tracked(
                    d,
                    &theme::FONT_LABEL,
                    "INERT",
                    theme::MARGIN_X + w + 2 * ARROW_GAP,
                    AMOUNT_Y,
                    theme::MID,
                    theme::LABEL_TRACKING,
                );
            }
        }
        _ => {
            label(d, "NO DESTINATIONS", theme::MARGIN_X, theme::MID);
        }
    }
    hint::draw(d, hint, theme::MARGIN_X, HINT_Y);
    let routes = (0..state.rows())
        .map(|r| state.row_source(r).index())
        .flat_map(|r| (0..state.num_cols()).map(move |c| (r, c)))
        .filter(|&(r, c)| state.is_present(r, c))
        .count();
    let mut buf = FmtBuf::new();
    fmt_stats(&mut buf, routes, state.num_dests);
    draw::text(
        d,
        &theme::FONT_LABEL,
        buf.as_str(),
        theme::MARGIN_X,
        STATS_Y,
        theme::MID,
    );
}

/// Bit `c`: grid column `c` is a param `view::dimmed` rules inapplicable
/// (MORPH while ALG A = ALG B), so its routes do nothing. Never VCA: AMP's
/// BASE is dimmed only until a route into it exists (ADR 0292).
pub fn inert_dests(state: &MatrixState, sound: &crate::preset::Sound) -> u32 {
    (0..state.num_cols()).fold(0, |m, c| match state.col_dest(c) {
        Some(d)
            if state.col(c) != Col::Fixed(FixedCol::Vca)
                && crate::ui::view::dimmed(d.addr, sound) =>
        {
            m | 1 << c
        }
        _ => m,
    })
}
