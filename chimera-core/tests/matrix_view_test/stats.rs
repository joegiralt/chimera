// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The stats line must not overflow the 32-byte `FmtBuf`
/// at the worst case — `MAX_MOD_SOURCES` × `MAX_DESTS` routes, `MAX_DESTS`
/// of `MAX_DESTS` destinations. The original `"{} OF {} DESTINATIONS"`
/// wording produced `"128 ROUTES   16 OF 16 DESTINATIONS"` (34 bytes),
/// silently truncated by `FmtBuf`. The shortened wording must fit and must
/// not be truncated.
#[test]
fn stats_line_fits_untruncated_at_max_counts() {
    use chimera_core::modulation::MAX_MOD_SOURCES;
    use chimera_core::ui::fmt::FmtBuf;
    use chimera_core::ui::mod_grid::{MAX_DESTS, fmt_stats};

    let max_routes = MAX_MOD_SOURCES * MAX_DESTS;
    let mut buf = FmtBuf::new();
    fmt_stats(&mut buf, max_routes, MAX_DESTS);

    let want = format!(
        "{} ROUTES   {} OF {} DEST",
        max_routes, MAX_DESTS, MAX_DESTS
    );
    assert!(
        want.len() <= 32,
        "test's own expectation must fit FmtBuf: {} bytes",
        want.len()
    );
    assert_eq!(
        buf.as_str(),
        want,
        "stats line must be produced in full, not truncated"
    );
}

/// The same worst case, rendered: `draw_grid` must not panic or draw outside
/// the screen when every cell of a full matrix is routed.
#[test]
fn stats_line_renders_at_max_counts_without_overflow() {
    use chimera_core::addr::{BlockRef, ParamAddr};
    use chimera_core::block::ParamId;
    use chimera_core::modulation::MAX_MOD_SOURCES;
    use chimera_core::ui::mod_grid::{MAX_DESTS, MatrixState, ModDest, draw_grid};

    let mut m = MatrixState::new();
    let names: [&'static str; MAX_MOD_SOURCES] = core::array::from_fn(|_| "S0");
    m.rebuild_sources(&names);
    for (i, dest) in m.dests.iter_mut().enumerate().take(MAX_DESTS) {
        *dest = Some(ModDest {
            addr: ParamAddr::new(BlockRef::Filter, ParamId(i as u8 % 6)),
            label: [b'X'; 8],
        });
    }
    m.num_dests = MAX_DESTS;
    for r in 0..m.num_sources {
        for c in 0..m.num_dests {
            m.amounts[r][c] = 1;
        }
    }
    let mut fb = Fb::new();
    draw_grid(&mut fb, &m, m.current_amount(), 0);
    assert_eq!(fb.oob, 0);
}

/// The selected cell's amount prints the target from the first frame
/// (private #559) while its fill eases, and a dirty render matches a full render on
/// every frame of the way.
#[test]
fn the_selected_amount_prints_its_target() {
    let mut ui = ui_for("mod_matrix");
    let mut dirty = Fb::new();
    ui.render_dirty_with_scope(&mut dirty, &PerfStats::zero(), &scope_fixture());
    let full = |ui: &chimera_core::ui::UiState| {
        let mut fb = Fb::new();
        ui.render_with_scope(&mut fb, &PerfStats::zero(), &scope_fixture());
        fb
    };
    let shows =
        |fb: &Fb, t: &str| same_cell(fb, &cell_as(fb.px[0], 0, 3, theme::ACCENT, Some(t)), 0, 3);
    assert!(shows(&full(&ui), "+42"));
    feed(&mut ui, Input::turn(EncoderId::E, 85)); // +42 → +127
    for frame in 0..60 {
        ui.update(UiTick::for_test());
        ui.render_dirty_with_scope(&mut dirty, &PerfStats::zero(), &scope_fixture());
        let fb = full(&ui);
        assert!(
            dirty.px == fb.px,
            "frame {frame}: dirty render == full render"
        );
        assert!(shows(&fb, "+127"), "frame {frame}: cell prints the target");
    }
}
