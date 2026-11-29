// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// More destinations than columns: the grid scrolls, shows `<`, and the
/// cursor stays on screen.
#[test]
fn a_wide_matrix_scrolls_with_the_cursor() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::block::ParamId;
    use chimera_core::ui::mod_grid::{MAX_DESTS, MatrixState, ModDest, draw_grid};
    let mut m = MatrixState::new();
    m.rebuild_sources(&["ENV", "LFO"]);
    for (i, dest) in m.dests.iter_mut().enumerate().take(MAX_DESTS) {
        *dest = Some(ModDest {
            addr: ParamAddr::new(BlockRef::Filter, ParamId(i as u8 % 6)),
            label: [b'X'; 8],
        });
    }
    m.num_dests = MAX_DESTS;
    m.move_col(m.num_cols() as i8 - 1);
    assert_eq!(m.scroll_x, m.num_cols() - m.visible_cols());
    let mut fb = Fb::new();
    draw_grid(&mut fb, &m, m.current_amount(), 0);
    assert_eq!(fb.oob, 0);
    let (x, y) = cell_origin(m.visible_cols() - 1, 0, m.rows());
    assert_eq!(
        fb.at(x, y),
        theme::ACCENT,
        "cursor in the last visible column"
    );
}

/// The grid stays put until the cursor passes the last visible column, then
/// follows it one column at a time, and back.
#[test]
fn sideways_scroll_starts_past_the_last_visible_column() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::block::ParamId;
    use chimera_core::ui::mod_grid::{MatrixState, ModDest};
    let mut m = MatrixState::new();
    m.rebuild_sources(&["ENV"]);
    for (i, dest) in m.dests.iter_mut().enumerate().take(4) {
        *dest = Some(ModDest {
            addr: ParamAddr::new(BlockRef::Filter, ParamId(i as u8 % 6)),
            label: [0; 8],
        });
    }
    m.num_dests = 4; // eight columns with the fixed four
    let vis = m.visible_cols();
    let mut seen = vec![];
    for _ in 0..8 {
        seen.push(m.scroll_x);
        m.move_col(1);
    }
    assert_eq!(seen, [0, 0, 0, 0, 0, 1, 2, 3]);
    assert_eq!(m.scroll_x, 8 - vis);
    m.move_col(-(vis as i8));
    assert_eq!((m.sel_col, m.scroll_x), (2, 2));
}

/// Scrolling sideways (encoder D) drags the cursor along when its column
/// would leave the screen, so the readout never names a hidden cell; a
/// cursor still on screen stays put.
#[test]
fn scrolling_sideways_keeps_the_cursor_on_screen() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::block::ParamId;
    use chimera_core::ui::mod_grid::{MatrixState, ModDest};
    let mut m = MatrixState::new();
    m.rebuild_sources(&["ENV"]);
    for (i, dest) in m.dests.iter_mut().enumerate().take(4) {
        *dest = Some(ModDest {
            addr: ParamAddr::new(BlockRef::Filter, ParamId(i as u8 % 6)),
            label: [0; 8],
        });
    }
    m.num_dests = 4; // eight columns with the fixed four
    let vis = m.visible_cols();
    m.move_col(2);
    m.scroll_h(1);
    assert_eq!((m.sel_col, m.scroll_x), (2, 1), "still on screen: stays");
    m.scroll_h(10);
    assert_eq!((m.sel_col, m.scroll_x), (3, 3), "left edge pulls it right");
    m.move_col(4);
    assert_eq!(m.sel_col, 7);
    m.scroll_h(-10);
    assert_eq!(
        (m.sel_col, m.scroll_x),
        (vis - 1, 0),
        "right edge pulls it left"
    );
    let mut empty = MatrixState::new();
    empty.rebuild_sources(&["ENV"]);
    empty.scroll_h(3);
    assert_eq!(
        (empty.sel_col, empty.scroll_x),
        (0, 0),
        "the fixed four fit"
    );
}

/// Private issue #11 fix round 1: `clamp_cursor`'s `scroll_x` must follow the same
/// rule as `scroll_h` (`num_dests.saturating_sub(visible_cols())`), not
/// `num_dests - 1`, so destinations that fit on screen are not left
/// scrolled out of view.
#[test]
fn clamp_cursor_does_not_hide_columns_that_fit_on_screen() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::block::ParamId;
    use chimera_core::ui::mod_grid::{MatrixState, ModDest};
    let mut m = MatrixState::new();
    m.rebuild_sources(&["ENV", "LFO"]);
    for (i, dest) in m.dests.iter_mut().enumerate().take(4) {
        *dest = Some(ModDest {
            addr: ParamAddr::new(BlockRef::Filter, ParamId(i as u8 % 6)),
            label: [b'X'; 8],
        });
    }
    m.num_dests = 4; // eight columns with the fixed four
    m.move_col(7); // scroll right: scroll_x lands at 8 - visible_cols()
    assert_eq!(m.scroll_x, 8 - m.visible_cols());

    // Switch to a Part with no registry columns -- the fixed four fit.
    m.num_dests = 0;
    m.clamp_cursor();
    assert_eq!(
        m.scroll_x, 0,
        "every column fits on screen -- must not stay scrolled"
    );
    assert_eq!(m.sel_col, 3);
}
