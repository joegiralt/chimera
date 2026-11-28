// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn braid_reads_its_set_values() {
    let b = |mode: f32| Braid::from_set([mode, 0.5, 0.5, 0.5], None, 0);
    // OFF a straight line; I two strands; II two, faster; I+II three;
    // FLANGER and PHASER two, a side each.
    let strands: Vec<_> = (0..6).map(|m| b(m as f32 / 5.0).strands()).collect();
    assert_eq!(strands, [0, 2, 2, 3, 2, 2]);
    let at = |mode: f32, frame| Braid::from_set([mode, 0.5, 0.5, 0.5], None, frame);
    assert!(
        at(2.0 / 5.0, 100).twist() != at(1.0 / 5.0, 100).twist(),
        "II twists faster"
    );
    assert_eq!(
        b(3.0 / 5.0).mode,
        chimera_core::dsp::chorus::ChorusMode::JunoBoth
    );
    assert_eq!(b(1.0).mode, chimera_core::dsp::chorus::ChorusMode::Phaser);
    // RATE is how fast the twist travels: frame 0 is still, rate 0 slowest.
    let rate = |r: f32| Braid::from_set([1.0 / 5.0, r, 0.5, 0.5], None, 20).twist();
    assert!(rate(1.0) > rate(0.0));
    assert!(Gauge::Braid(b(1.0)).animates());
}

fn braid_box(x: i32, y: i32) -> bool {
    (theme::BRAID_X..theme::BRAID_X + theme::BRAID_W).contains(&x)
        && (theme::BRAID_Y..theme::BRAID_Y + theme::BRAID_H).contains(&y)
}

#[test]
fn glyph_braid_page_moves_only_inside_its_box() {
    use chimera_core::dsp::chorus::ChorusParams;
    // Every chorus param carries the braid.
    for id in [
        ChorusParams::MODE,
        ChorusParams::RATE,
        ChorusParams::DEPTH,
        ChorusParams::MIX,
    ] {
        let g = ParamAddr::new(BlockRef::Chorus, id).spec().unwrap().glyph;
        assert_eq!(g, FocusGlyph::Composite(CompositeId::ChorusBraid));
    }
    let mut ui = braid_ui(EncoderId::B);
    assert_eq!(ui.focused_slot(), 1);
    let a = render_ui(&ui);
    assert_eq!(a.oob, 0);
    assert_eq!(arc_top(&a), theme::BG, "no arc");
    ui.update(UiTick::for_test());
    let b = render_ui(&ui);
    let mut inside = 0;
    for y in 0..H as i32 {
        for x in 0..W as i32 {
            if a.at(x, y) != b.at(x, y) {
                assert!(braid_box(x, y), "({x}, {y}) moved outside the box");
                inside += 1;
            }
        }
    }
    assert!(inside > 0, "the braid moves on the clock");
}

/// Each frame the braid redraws its box alone, and the screen stays what
/// a full render draws.
#[test]
fn braid_redraws_only_its_box_each_frame() {
    let mut ui = braid_ui(EncoderId::C);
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
        let rows = (
            theme::BRAID_Y as u16,
            (theme::BRAID_Y + theme::BRAID_H) as u16,
        );
        assert_eq!(flushed, [rows]);
        let mut full = Fb::new();
        ui.render_with_scope(&mut full, &perf, &scope_fixture());
        assert!(fb.px == full.px, "dirty frame matches a full render");
    }
}

/// The focused param is emphasised: same frame, a different braid.
#[test]
fn braid_emphasises_the_focused_param() {
    let shots: Vec<_> = [EncoderId::A, EncoderId::B, EncoderId::C, EncoderId::D]
        .into_iter()
        .map(|e| {
            let mut ui = braid_ui(e);
            // Same clock frame for every shot.
            while ui.clock().frame() < 200 {
                ui.update(UiTick::for_test());
            }
            render_ui(&ui)
        })
        .collect();
    let boxed = |fb: &Fb| -> Vec<_> {
        (theme::BRAID_Y..theme::BRAID_Y + theme::BRAID_H)
            .flat_map(|y| (theme::BRAID_X..theme::BRAID_X + theme::BRAID_W).map(move |x| (x, y)))
            .map(|(x, y)| fb.at(x, y))
            .collect()
    };
    for i in 0..4 {
        for j in i + 1..4 {
            assert_ne!(boxed(&shots[i]), boxed(&shots[j]), "focus {i} vs {j}");
        }
    }
}

/// A composite clears its box each frame: no value its params can show
/// may reach into it.
#[test]
fn composite_values_stay_clear_of_the_box() {
    const GAP: i32 = 4;
    for b in BlockRef::ALL {
        for s in b.specs() {
            let FocusGlyph::Composite(id) = s.glyph else {
                continue;
            };
            let box_x = match id {
                CompositeId::ChorusBraid => theme::BRAID_X,
                CompositeId::DelayRings => theme::RINGS_X,
                CompositeId::Reverb => theme::CUBE_X,
            };
            for w in value_texts(s) {
                // The braid keeps its box for a long word (FLANGER) at the
                // readout size, as TAPE's glyph does.
                let big = draw::text_width(&theme::FONT_FOCUS, &w, 0);
                let fits = theme::FOCUS_VALUE_X + big + GAP <= box_x;
                let font = if id == CompositeId::ChorusBraid && !fits {
                    &theme::FONT_READOUT
                } else {
                    &theme::FONT_FOCUS
                };
                let right = theme::FOCUS_VALUE_X + draw::text_width(font, &w, 0);
                assert!(
                    right + GAP <= box_x,
                    "{b:?}.{} {w}: ends at {right}",
                    s.ident
                );
            }
        }
    }
}

/// While a MIX+PLUS status shows, the band carries no gauge: the clock
/// must not paint the braid over the message.
#[test]
fn a_status_stops_the_glyph_redrawing() {
    status_stops_redrawing(braid_ui(EncoderId::B));
    status_stops_redrawing(rings_ui(EncoderId::A));
    status_stops_redrawing(cube_ui(EncoderId::A));
}

fn status_stops_redrawing(mut ui: UiState) {
    feed(&mut ui, Input::chord(ButtonId::Mix, ButtonId::Plus));
    assert!(ui.prime_status().is_some(), "FX params aren't modulatable");
    let mut fb = Fb::new();
    let perf = chimera_core::ui::perf::PerfStats::zero();
    ui.render_dirty_with_scope(&mut fb, &perf, &scope_fixture());
    ui.update(UiTick::for_test());
    let flushed: Vec<_> = ui
        .render_dirty_with_scope(&mut fb, &perf, &scope_fixture())
        .into_iter()
        .filter(|&(a, b)| a != b)
        .collect();
    assert!(flushed.is_empty(), "{flushed:?}");
    let mut full = Fb::new();
    ui.render_with_scope(&mut full, &perf, &scope_fixture());
    assert!(fb.px == full.px);
}
