// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Grid and readout keys (`MatrixState.rev`, cursor, scroll): every matrix
/// edit — cursor, amount, MIX+MINUS delete, MIX+PLUS prime, a sideways
/// scroll — redraws what changed, so a dirty render equals a full one.
#[test]
fn matrix_edits_redraw_through_the_region_keys() {
    let mut ui = ui_for("mod_matrix");
    let mut dirty = Fb::new();
    let check = |ui: &mut chimera_core::ui::UiState, dirty: &mut Fb, what: &str| {
        settle(ui);
        ui.render_dirty_with_scope(dirty, &PerfStats::zero(), &scope_fixture());
        let mut fb = Fb::new();
        ui.render_with_scope(&mut fb, &PerfStats::zero(), &scope_fixture());
        assert!(dirty.px == fb.px, "{what}: dirty render == full render");
        fb
    };
    let before = check(&mut ui, &mut dirty, "start");
    feed(&mut ui, Input::turn(EncoderId::B, 1));
    let moved = check(&mut ui, &mut dirty, "cursor");
    assert!(
        rows(&before, GRID_BOTTOM, READOUT_Y + 3) != rows(&moved, GRID_BOTTOM, READOUT_Y + 3),
        "readout follows the cursor"
    );
    feed(&mut ui, Input::turn(EncoderId::E, 12));
    let set = check(&mut ui, &mut dirty, "amount");
    feed(&mut ui, Input::turn(EncoderId::E, 30));
    ui.update(UiTick::for_test()); // mid-lerp: the readout's amount alone moves
    ui.render_dirty_with_scope(&mut dirty, &PerfStats::zero(), &scope_fixture());
    let mut fb = Fb::new();
    ui.render_with_scope(&mut fb, &PerfStats::zero(), &scope_fixture());
    assert!(
        dirty.px == fb.px,
        "amount lerp: dirty render == full render"
    );
    assert!(
        rows(&set, READOUT_Y + 3, AMOUNT_Y + 3) != rows(&fb, READOUT_Y + 3, AMOUNT_Y + 3),
        "the readout's amount follows the lerp"
    );
    check(&mut ui, &mut dirty, "amount settled");
    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Minus));
    assert!(!ui.matrix_state.is_present(1, 1), "MIX+MINUS deletes");
    let fb = check(&mut ui, &mut dirty, "delete");
    assert!(same_cell(
        &fb,
        &cell_as(fb.px[0], 1, 3, theme::ACCENT, None),
        1,
        3
    ));
    // MIX+PLUS on FLT's Q (already a fixed column), then FLT › FX's INPUT
    // and SOFT's TONE and LEVEL: seven columns, past the visible five, so
    // the grid scrolls sideways.
    let prime = |ui: &mut chimera_core::ui::UiState, enc| {
        feed(ui, Input::turn(enc, 1));
        feed(ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
    };
    let dests = ui.matrix_state.num_dests;
    for _ in 0..2 {
        feed(&mut ui, Input::press(ButtonId::Minus)); // → FLT
    }
    prime(&mut ui, EncoderId::C);
    feed(&mut ui, Input::turn(EncoderId::B, 1)); // FX SOFT
    feed(&mut ui, Input::press(ButtonId::Edit));
    feed(&mut ui, Input::press(ButtonId::Edit)); // → FLT › FX
    for enc in [EncoderId::A, EncoderId::C, EncoderId::D] {
        prime(&mut ui, enc);
    }
    for _ in 0..2 {
        feed(&mut ui, Input::press(ButtonId::Plus)); // → MTX
    }
    assert_eq!(ui.matrix_state.num_dests, dests + 3, "MIX+PLUS primes");
    check(&mut ui, &mut dirty, "primed");
    let col = ui.matrix_state.sel_col;
    feed(&mut ui, Input::turn(EncoderId::D, 1));
    assert_eq!(
        (ui.matrix_state.sel_col, ui.matrix_state.scroll_x),
        (col, 1)
    );
    check(&mut ui, &mut dirty, "scrolled, cursor still");
    feed(&mut ui, Input::turn(EncoderId::B, 8));
    assert!(ui.matrix_state.scroll_x > 0);
    let fb = check(&mut ui, &mut dirty, "scrolled");
    let (x, y) = cell_origin(
        ui.matrix_state.visible_cols() - 1,
        ui.matrix_state.sel_row,
        ui.matrix_state.rows(),
    );
    assert_eq!(fb.at(x, y), theme::ACCENT, "cursor on screen");
}

#[test]
fn matrix_dirty_render_equals_full_render() {
    assert!(render("mod_matrix").px == render_dirty("mod_matrix").px);
}
