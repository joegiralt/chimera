// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// DRUM's PAD and MACHINE show the machine's icon large (ADR 0265);
/// no other pad cell does.
#[test]
fn pad_and_machine_show_the_machine_large() {
    use chimera_core::dsp::drum::params::PAD_SPECS;
    assert_eq!(View::SelectPad.glyph(), FocusGlyph::Drum);
    for s in &PAD_SPECS {
        let drum = s.glyph == FocusGlyph::Drum;
        assert_eq!(drum, s.ident == "MACHINE", "Pad.{}", s.ident);
    }
}

/// Every machine's name reads beside its icon, and the icon stays.
#[test]
fn every_machine_name_fits_beside_its_icon() {
    use chimera_core::dsp::drum::types::Machine;
    use chimera_core::ui::components::{Layout, fit_gauge, layout};
    for m in Machine::ALL {
        let name = chimera_core::dsp::drum::laws::spec(m).name;
        let g = Gauge::Drum(m.into());
        assert!(
            matches!(layout(name, &g), Layout::WithGauge | Layout::SmallBeside),
            "{name}"
        );
        assert_eq!(fit_gauge(name, g), g, "{name}");
    }
}

#[test]
fn anim_key_follows_the_clock_only_while_animating() {
    assert_eq!(anim_key(false, 7), 0);
    assert_eq!(anim_key(false, 8), 0);
    assert_ne!(anim_key(true, 7), anim_key(true, 8));
    let arc = Gauge::Arc {
        value: 0.5,
        bipolar: false,
    };
    assert!(!arc.animates());
    assert!(!Gauge::None.animates());
    assert!(!Gauge::Switch { on: 1.0 }.animates());
}

#[test]
fn the_clock_ticks_once_a_frame() {
    let mut ui = UiState::new();
    let t = ui.clock().frame();
    ui.update(UiTick::for_test());
    ui.update(UiTick::for_test());
    assert_eq!(ui.clock().frame(), t.wrapping_add(2));
}

#[test]
fn an_arc_focus_band_does_not_redraw_on_the_clock() {
    let mut ui = UiState::new();
    settle(&mut ui);
    render_dirty_ui(&mut ui);
    let before = ui.drawn_key(RegionKind::Focus);
    for _ in 0..5 {
        ui.update(UiTick::for_test());
    }
    render_dirty_ui(&mut ui);
    assert_eq!(ui.drawn_key(RegionKind::Focus), before);
}

#[test]
fn only_the_matrix_demo_page_is_the_matrix() {
    for (n, b) in reg::DEMO_BLOCKS.iter().enumerate() {
        let mut ui = UiState::new();
        screen::to_demo(&mut ui, n);
        assert!(core::ptr::eq(ui.page_def(), b.def), "node {n}");
        let matrix = ui.page_def().layout == PageLayout::Matrix;
        assert_eq!(
            ui.page() == PageKey::Legacy(PageId::Demo(reg::DEMO_MATRIX.id)),
            matrix,
            "node {n}"
        );
    }
}
