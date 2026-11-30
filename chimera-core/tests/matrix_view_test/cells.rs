// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Every route prints its amount in a lit cell (0 unlit, in the rest
/// grey); an absent route is an empty outline; the cursor's is the accent.
#[test]
fn cells_print_their_amounts_and_the_cursor_is_outlined() {
    let fb = render("mod_matrix");
    let bg = fb.px[0];
    for (ci, vi, edge, route) in [
        (0, 0, theme::FAINT, Some("+20")),
        (3, 0, theme::FAINT, Some("-30")),  // ENV1 → FOLD
        (0, 3, theme::ACCENT, Some("+42")), // LFO1, fourth row
        (3, 3, theme::FAINT, None),
        (1, 0, theme::FAINT, None),      // Q: no route
        (0, 7, theme::FAINT, Some("0")), // NOTE → FREQ, the default pitch route
    ] {
        assert!(
            same_cell(&fb, &cell_as(bg, ci, vi, edge, route), ci, vi),
            "cell {ci},{vi}"
        );
    }
}

/// All eleven sources are rows at once: no vertical scroll.
#[test]
fn every_source_is_a_row_on_screen() {
    let mut ui = ui_for("mod_matrix");
    let m = &ui.matrix_state;
    assert_eq!(m.num_sources, 11);
    let fb = render("mod_matrix");
    for vi in 0..11 {
        let (_, y) = cell_origin(0, vi, R);
        let label =
            (y..y + cell_h(R)).any(|y| (theme::MARGIN_X..40).any(|x| fb.at(x, y) != theme::BG));
        assert!(label, "row {vi} labelled");
        assert_ne!(
            fb.at(cell_origin(1, vi, R).0, y),
            theme::BG,
            "row {vi} has cells"
        );
    }
    assert!(cell_origin(0, R - 1, R).1 + cell_h(R) <= GRID_BOTTOM);
    // The cursor stops on the last row: OP6's, on ALGO.
    feed(&mut ui, Input::turn(EncoderId::A, 10));
    assert_eq!(ui.matrix_state.rows(), 13);
    assert_eq!(ui.matrix_state.sel_row, 12);
    let before = ui.matrix_state.clone();
    feed(&mut ui, Input::turn(EncoderId::C, 3));
    let after = &ui.matrix_state;
    assert_eq!(
        (after.sel_row, after.sel_col, after.scroll_x, after.rev),
        (before.sel_row, before.sel_col, before.scroll_x, before.rev),
        "C does nothing on MTX"
    );
}

#[test]
fn the_amount_lerps() {
    let mut ui = ui_for("mod_matrix");
    let before = ui.renderer.anim[MATRIX_AMOUNT_SLOT].current();
    feed(&mut ui, Input::turn(EncoderId::E, 40));
    ui.update(UiTick::for_test());
    let (now, target) = (
        ui.renderer.anim[MATRIX_AMOUNT_SLOT].current(),
        ui.renderer.anim[MATRIX_AMOUNT_SLOT].target(),
    );
    assert!(before < now && now < target, "{before} < {now} < {target}");
    assert_eq!(amount_of(target), 82);
}

/// An empty registry still shows the four permanent columns, FREQ, Q,
/// VCA and FOLD, and no `NO DESTINATIONS`.
#[test]
fn an_empty_registry_shows_the_fixed_columns() {
    use chimera_core::modulation::FixedCol;
    use chimera_core::modulation::ModSource;
    use chimera_core::ui::mod_grid::{Col, GRID_COL_W, GRID_NAME_Y, GRID_X};
    let mut ui = chimera_core::ui::UiState::new();
    ui.project_mut()
        .edit_part(PartId::ALL[0])
        .sound
        .mod_state
        .clear_fixed(ModSource::Env1.index(), FixedCol::Freq);
    feed(&mut ui, Input::press(ButtonId::B2));
    feed(&mut ui, Input::press(ButtonId::B1)); // via Part 2: Part 1's home
    for _ in 0..5 {
        feed(&mut ui, Input::press(ButtonId::Plus)); // → MOD: MTX
    }
    let m = &ui.matrix_state;
    assert_eq!((m.num_dests, m.num_cols()), (0, 4));
    for (c, f) in FixedCol::ALL.into_iter().enumerate() {
        assert_eq!(m.col(c), Col::Fixed(f));
    }
    settle(&mut ui);
    let mut fb = Fb::new();
    ui.render_with_scope(&mut fb, &PerfStats::zero(), &scope_fixture());
    assert_eq!(fb.oob, 0);
    let want = drawn(fb.px[0], |d| {
        draw::text_tracked(
            d,
            &theme::FONT_LABEL,
            "NO DESTINATIONS",
            theme::MARGIN_X,
            READOUT_Y,
            theme::MID,
            1,
        );
    });
    assert!(rows(&fb, GRID_BOTTOM, READOUT_Y + 3) != rows(&want, GRID_BOTTOM, READOUT_Y + 3));
    let (x, y) = cell_origin(3, 0, R);
    assert_ne!(fb.at(x, y), theme::BG, "FOLD's cells");
    let name = |c: usize| {
        let x = GRID_X + c as i32 * GRID_COL_W;
        (GRID_NAME_Y - 8..GRID_NAME_Y + 2)
            .any(|y| (x..x + GRID_COL_W).any(|x| fb.at(x, y) != theme::BG))
    };
    assert!((0..4).all(name), "four headers");
    assert!(!name(4), "no fifth");
    let mut dirty = Fb::new();
    ui.render_dirty_with_scope(&mut dirty, &PerfStats::zero(), &scope_fixture());
    assert!(dirty.px == fb.px);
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
    let mut matrix = MatrixState::new();
    matrix.rebuild_sources(&["ENV", "LFO"]);
    matrix.num_dests = 0;
    matrix.sel_col = FIXED_COLS + 1; // stale: no destination at this column
    matrix.adjust_amount(50);
    assert_eq!(
        matrix.amounts[0][1], 0,
        "no destination at this column -- must not write"
    );
}
