// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn cube_reads_its_set_values() {
    use chimera_core::ui::glyph::Cube;
    // SIZE, TIME, DAMP, MIX, SMEAR, RATE.
    let c = |size: f32, time: f32| Cube::from_set([size, time, 0.5, 0.5, 0.0, 0.5], None, 0);
    // SIZE grows the room.
    assert!(c(1.0, 0.5).half() > c(0.0, 0.5).half());
    // TIME: how long the afterimage trails; none at 0.
    assert_eq!(c(0.5, 0.0).trails(), 0);
    assert!(c(0.5, 1.0).trails() > c(0.5, 0.4).trails());
    // It turns on the clock.
    let at = |frame| Cube::from_set([0.5; 6], None, frame).turn();
    assert_ne!(at(0), at(20));
    assert!(Gauge::Cube(c(0.5, 0.5)).animates());
}

fn cube_box(x: i32, y: i32) -> bool {
    (theme::CUBE_X..theme::CUBE_X + theme::CUBE_W).contains(&x)
        && (theme::CUBE_Y..theme::CUBE_Y + theme::CUBE_H).contains(&y)
}

#[test]
fn glyph_cube_page_moves_only_inside_its_box() {
    // Every reverb knob carries the composite; TYPE, SYNC and ROLE are
    // words; REV › DUCK's (ADR 0295) are the duck's, not the room's: arcs.
    for s in BlockRef::Reverb.specs() {
        if matches!(s.ident, "TYPE" | "SYNC" | "ROLE") {
            assert_eq!(s.glyph, NONE, "{}", s.ident);
            continue;
        }
        if matches!(s.ident, "DUCK" | "DUCK_RELEASE") {
            assert_eq!(s.glyph, FocusGlyph::Arc, "{}", s.ident);
            continue;
        }
        assert_eq!(s.glyph, CUBE, "{}", s.ident);
        for w in value_texts(s) {
            let right = theme::FOCUS_VALUE_X + draw::text_width(&theme::FONT_FOCUS, &w, 0);
            assert!(right + 4 <= theme::CUBE_X, "{} {w}", s.ident);
        }
    }
    let mut ui = cube_ui(EncoderId::A);
    let a = render_ui(&ui);
    assert_eq!(a.oob, 0);
    assert_eq!(arc_top(&a), theme::BG, "no arc");
    for _ in 0..3 {
        ui.update(UiTick::for_test());
    }
    let b = render_ui(&ui);
    let mut inside = 0;
    for y in 0..H as i32 {
        for x in 0..W as i32 {
            if a.at(x, y) != b.at(x, y) {
                assert!(cube_box(x, y), "({x}, {y}) moved outside the box");
                inside += 1;
            }
        }
    }
    assert!(inside > 0, "the cube turns on the clock");
}

#[test]
fn cube_redraws_only_its_box_each_frame() {
    let mut ui = cube_ui(EncoderId::B);
    let mut fb = Fb::new();
    let perf = chimera_core::ui::perf::PerfStats::zero();
    ui.render_dirty_with_scope(&mut fb, &perf, &scope_fixture());
    for _ in 0..3 {
        ui.update(UiTick::for_test());
        let flushed: Vec<_> = ui
            .render_dirty_with_scope(&mut fb, &perf, &scope_fixture())
            .into_iter()
            .filter(|&(a, b)| a != b)
            .collect();
        let rows = (theme::CUBE_Y as u16, (theme::CUBE_Y + theme::CUBE_H) as u16);
        assert_eq!(flushed, [rows]);
        let mut full = Fb::new();
        ui.render_with_scope(&mut full, &perf, &scope_fixture());
        assert!(fb.px == full.px, "dirty frame matches a full render");
    }
}

#[test]
fn cube_emphasises_the_focused_param() {
    let shots: Vec<_> = SIX[..5]
        .iter()
        .map(|&e| {
            let mut ui = cube_ui(e);
            while ui.clock().frame() < 200 {
                ui.update(UiTick::for_test());
            }
            render_ui(&ui)
        })
        .collect();
    let boxed = |fb: &Fb| -> Vec<_> {
        (theme::CUBE_Y..theme::CUBE_Y + theme::CUBE_H)
            .flat_map(|y| (theme::CUBE_X..theme::CUBE_X + theme::CUBE_W).map(move |x| (x, y)))
            .map(|(x, y)| fb.at(x, y))
            .collect()
    };
    for i in 0..5 {
        for j in i + 1..5 {
            assert_ne!(boxed(&shots[i]), boxed(&shots[j]), "focus {i} vs {j}");
        }
    }
}
