// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Mod matrix page (UI refresh spec § Page types, private #161): an amount grid
//! with every source on screen, then a one-line readout of the route.

#[path = "../screen/mod.rs"]
mod screen;

use chimera_core::dsp::tape_engine::TapeMachine;
use chimera_core::project::PartId;
use chimera_core::ui::animation::UiTick;
use chimera_core::ui::draw;
use chimera_core::ui::mod_grid::{
    AMOUNT_Y, CELL_W, GRID_BOTTOM, READOUT_Y, cell_h, cell_origin, text_dy,
};

/// ALGO's rows: the eleven sources, OP5 and OP6 (the goldens' matrix).
const R: usize = 13;
use chimera_core::ui::perf::PerfStats;
use chimera_core::ui::renderer::{MATRIX_AMOUNT_SLOT, amount_of, amount_value};
use chimera_core::ui::theme;
use chimera_hal::{ButtonId, EncoderId};
use screen::*;

mod cells;
mod fits;
mod fx;
mod readout;
mod redraws;
mod scroll;
mod stats;

/// A blank frame drawn by `f`, for comparing a band of the screen.
fn drawn(bg: u16, f: impl FnOnce(&mut Fb)) -> Fb {
    let mut fb = Fb::new();
    fb.px.fill(bg);
    f(&mut fb);
    fb
}

fn rows(fb: &Fb, y0: i32, y1: i32) -> &[u16] {
    &fb.px[y0 as usize * W..y1 as usize * W]
}

/// Cell (`ci`, `vi`) as drawn: `edge` outline, and a route's fill and amount.
fn cell_as(
    bg: u16,
    ci: usize,
    vi: usize,
    edge: embedded_graphics::pixelcolor::Rgb565,
    route: Option<&str>,
) -> Fb {
    drawn(bg, |d| {
        let (x, y) = cell_origin(ci, vi, R);
        draw::round_outline(d, x, y, CELL_W, cell_h(R), 0, edge);
        match route {
            Some("0") => draw::text_center(
                d,
                &theme::FONT_LABEL_BOLD,
                "0",
                x + CELL_W / 2,
                y + text_dy(R),
                theme::BAR_REST,
                0,
            ),
            Some(t) => {
                draw::fill_rect(
                    d,
                    x + 1,
                    y + 1,
                    CELL_W - 2,
                    cell_h(R) - 2,
                    theme::ACCENT_SOFT,
                );
                draw::text_center(
                    d,
                    &theme::FONT_LABEL_BOLD,
                    t,
                    x + CELL_W / 2,
                    y + text_dy(R),
                    theme::ACCENT,
                    0,
                );
            }
            None => {}
        }
    })
}

fn same_cell(a: &Fb, b: &Fb, ci: usize, vi: usize) -> bool {
    let (x, y) = cell_origin(ci, vi, R);
    (y..y + cell_h(R)).all(|y| (x..x + CELL_W).all(|x| a.at(x, y) == b.at(x, y)))
}
