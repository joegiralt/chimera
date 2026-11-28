// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn matrix_dirty_render_equals_full_render() {
    assert!(render("mod_matrix").px == render_dirty("mod_matrix").px);
}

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

/// Every modulatable destination's column header fits `HEADER_MAX_W`
/// without clipping (a `short` where the label is too wide) and reads apart
/// from the others in its block.
#[test]
fn every_destination_header_fits_and_is_unique_in_its_block() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::ui::mod_grid::{HEADER_MAX_W, fit_header};
    for b in BlockRef::ALL {
        let mut seen = Vec::new();
        for spec in b.specs() {
            if !ParamAddr::new(b, spec.id).modulatable() {
                continue;
            }
            let full = spec.short.unwrap_or(spec.label);
            let w = draw::text_width(&theme::FONT_LABEL, full, 0);
            assert!(w <= HEADER_MAX_W, "{b:?} {full} is {w}px");
            assert_eq!(fit_header(spec), full, "{b:?} {full}: not clipped");
            assert!(!seen.contains(&full), "{b:?}: two {full} columns");
            seen.push(full);
        }
    }
}

/// Private issue #11: `adjust_amount` must not write past `num_dests`, independent
/// of how the cursor got there. `load_matrix`'s `clamp_cursor` is the fix a
/// user actually hits (see `priming_after_a_stale_cursor_does_not_inherit_a_phantom_amount`
/// in ui_routing_test.rs); this is the belt-and-suspenders check on
/// `adjust_amount` itself, direct on `MatrixState` since no button sequence
/// can leave the cursor stale here to exercise it through `UiState`.
#[test]
fn adjust_amount_is_a_no_op_past_num_dests() {
    use chimera_core::ui::mod_grid::{FIXED_COLS, MatrixState};
    let mut m = MatrixState::new();
    m.rebuild_sources(&["ENV", "LFO"]);
    m.num_dests = 0;
    m.sel_col = FIXED_COLS + 1; // stale: no destination at this column
    m.adjust_amount(50);
    assert_eq!(
        m.amounts[0][1], 0,
        "no destination at this column -- must not write"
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
