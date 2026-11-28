// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Plus four times from Part 1's home: the MOD node, whose home is the
/// matrix.
fn to_matrix(ui: &mut UiState) {
    part_1_home(ui);
    for _ in 0..4 {
        feed(ui, Input::press(ButtonId::Plus));
    }
    assert_eq!(
        ui.page(),
        chimera_core::ui::page::PageKey::Part {
            def: chimera_core::ui::block_registry::MOD_MATRIX.id,
            op: chimera_core::addr::Op::A
        }
    );
}

/// Deleting a route at 0 changes no amount, but the dirty render redraws
/// the grid (the desktop and the firmware draw through `render_dirty`).
#[test]
fn deleting_a_route_at_zero_redraws_the_grid() {
    use chimera_core::ui::page::PageLayout;
    use chimera_core::ui::perf::PerfStats;
    use chimera_core::ui::region::{RegionKind, layout_regions};
    let mut ui = crate::screen::stack_ui();
    to_matrix(&mut ui); // E1 → CUTOFF, present at 0
    let (mut fb, perf, scope) = (Fb::new(), PerfStats::zero(), scope_fixture());
    ui.render_dirty_with_audio(&mut fb, &perf, None, &scope);
    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Minus));
    let flushed = ui.render_dirty_with_audio(&mut fb, &perf, None, &scope);
    let &(_, y0, y1) = layout_regions(PageLayout::Matrix)
        .iter()
        .find(|r| r.0 == RegionKind::Grid)
        .unwrap();
    assert!(flushed.contains(&(y0, y1)), "{flushed:?}");
}

/// MIX+MINUS on a matrix cell deletes its route; the FM1 knob shows a dash
/// until it is turned, and turning it creates the route.
#[test]
fn mix_minus_deletes_and_the_knob_recreates() {
    let mut ui = on_flt(EngineType::Algo);
    to_matrix(&mut ui); // cursor on E1 → FLT CUTOFF
    assert_eq!(ui.matrix_state.route(0, CUTOFF), Some(0));
    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Minus));
    assert_eq!(ui.matrix_state.route(0, CUTOFF), None, "deleted");
    // Deleting the route, not the column: LF1 and NTE stay.
    assert_eq!(
        ui.mod_state().fixed_present(FixedCol::Freq),
        1 << 1 | 1 << 7
    );
    assert_eq!(ui.matrix_state.col_of(CUTOFF), Some(0), "the column stays");
    part_1_home(&mut ui);
    for _ in 0..flt_node(EngineType::Algo) {
        feed(&mut ui, Input::press(ButtonId::Plus));
    }
    feed(&mut ui, Input::press(ButtonId::Edit)); // FLT › MOD
    feed(&mut ui, Input::turn(EncoderId::A, 3)); // FM1
    assert_eq!(
        ui.matrix_state.route(0, CUTOFF),
        Some(3),
        "created at 0, then turned"
    );
}

/// Rows `y0..y1`, columns `x0..x1` of two frames agree.
fn same_rect(a: &Fb, b: &Fb, (x0, x1): (i32, i32), (y0, y1): (i32, i32)) -> bool {
    (y0..y1).all(|y| (x0..x1).all(|x| a.at(x, y) == b.at(x, y)))
}

/// The "—" knob: with E1 → CUTOFF deleted, FLT › MOD's focused FM1 cell
/// draws a dash where the value goes (no value, no bar), through the dirty
/// render the desktop and firmware use.
#[test]
fn an_absent_route_knob_shows_a_dash() {
    use chimera_core::ui::components::{self, Cell, Look};
    use chimera_core::ui::perf::PerfStats;
    use chimera_core::ui::theme;
    let mut ui = on_flt(EngineType::Algo);
    feed(&mut ui, Input::press(ButtonId::Edit)); // FLT › MOD
    feed(&mut ui, Input::turn(EncoderId::A, 1)); // focus FM1
    feed(&mut ui, Input::turn(EncoderId::A, -1)); // back to 0, still present
    to_matrix(&mut ui);
    let (mut fb, perf, scope) = (Fb::new(), PerfStats::zero(), scope_fixture());
    ui.render_dirty_with_audio(&mut fb, &perf, None, &scope);
    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Minus));
    back_to_flt(&mut ui, true);
    feed(&mut ui, Input::turn(EncoderId::A, 0)); // FM1 focused
    settle(&mut ui);
    ui.render_dirty_with_audio(&mut fb, &perf, None, &scope);

    let (label, fmt) = ("ENV AMT", chimera_core::ui::page::ValFmt::Route);
    let (x, y) = (theme::MARGIN_X, theme::CELL_LABEL_Y);
    for dx in 0..12 {
        for dy in 0..2 {
            assert_eq!(
                fb.at(x + dx, y + theme::CELL_VALUE_DY - 5 + dy),
                theme::INK2
            );
        }
    }
    let mut want = Fb::new();
    want.px.fill(fb.px[0]);
    let c = Cell {
        label,
        text: "",
        value: 0.0,
        fmt,
        active: true,
        mod_amount: None,
        look: Look::Absent,
        motion: None,
        mini: None,
    };
    components::cell(
        &mut want,
        0,
        theme::CELL_LABEL_Y,
        Some(&c),
        chimera_core::ui::theme::TextSize::Normal,
    );
    assert!(
        same_rect(
            &fb,
            &want,
            (x, x + theme::CELL_COL_W),
            (y - 8, y + theme::CELL_ROW_H - 8)
        ),
        "the FM1 cell is a dash: no value text, no bar"
    );
}

/// On a CellGrid page (FLT › MOD's FM3 knob) the focus band reads `--`
/// as the cell does: in INK2, with no arc; its delete hint still shows
/// (ADR 0086: a gesture's hint shows wherever its cell is touched).
#[test]
fn an_absent_route_knob_reads_dashes_in_the_focus_band() {
    use chimera_core::ui::components;
    use chimera_core::ui::perf::PerfStats;
    use chimera_core::ui::theme;
    let mut ui = on_flt(EngineType::Algo);
    feed(&mut ui, Input::press(ButtonId::Edit));
    feed(&mut ui, Input::turn(EncoderId::C, 1)); // focus FM3
    feed(&mut ui, Input::turn(EncoderId::C, -1));
    to_matrix(&mut ui);
    feed(&mut ui, Input::turn(EncoderId::A, 3)); // row LFO1
    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Minus));
    assert_eq!(ui.matrix_state.route(1, CUTOFF), None);
    back_to_flt(&mut ui, true);
    settle(&mut ui);
    let mut fb = Fb::new();
    ui.render_with_scope(&mut fb, &PerfStats::zero(), &scope_fixture());

    let mut want = Fb::new();
    want.px.fill(fb.px[0]);
    components::focus_band(
        &mut want,
        "FREQ MOD LFO1",
        "--",
        chimera_core::ui::glyph::Gauge::Arc {
            value: ui.renderer.anim[2].current(),
            bipolar: chimera_core::ui::page::ValFmt::Route.is_bipolar(),
        },
        components::Look::Absent,
        None,
        chimera_core::ui::theme::TextSize::Normal,
    );
    chimera_core::ui::hint::focus(
        &mut want,
        chimera_core::ui::mod_grid::DELETE,
        chimera_core::ui::theme::TextSize::Normal,
        228,
    );
    assert!(same_rect(
        &fb,
        &want,
        (0, 240),
        (theme::HEADER_BOTTOM, theme::FOCUS_BOTTOM)
    ));
    let band: Vec<_> = (theme::HEADER_BOTTOM..theme::FOCUS_BOTTOM)
        .flat_map(|y| (0..240).map(move |x| (x, y)))
        .map(|(x, y)| fb.at(x, y))
        .collect();
    assert!(band.contains(&theme::INK2), "the dash is INK2");
    assert!(!band.contains(&theme::ACCENT), "no arc");
    assert!(band.contains(&theme::INK), "the hint's keys");
}

/// The Cells key carries the real looks: FLT › MOD's FM1 (slot 0) absent,
/// FM2 (slot 1) live, and the matrix's revision.
#[test]
fn the_cells_key_carries_the_looks() {
    use chimera_core::ui::components::Look;
    use chimera_core::ui::perf::PerfStats;
    use chimera_core::ui::region::{RegionData, RegionKind};
    let mut ui = on_flt(EngineType::Algo);
    to_matrix(&mut ui); // E1 → CUTOFF
    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Minus));
    back_to_flt(&mut ui, true);
    let mut fb = Fb::new();
    ui.render_dirty_with_audio(&mut fb, &PerfStats::zero(), None, &scope_fixture());
    let Some(RegionData::Cells {
        looks, matrix_rev, ..
    }) = ui.drawn_key(RegionKind::Cells)
    else {
        panic!("FLT › MOD has cells");
    };
    assert_eq!(looks & 3, Look::Absent as u32, "ENV AMT");
    assert_eq!(looks >> 2 & 3, Look::Live as u32, "KEYBOARD");
    assert_eq!(matrix_rev, ui.matrix_state.rev);
}
