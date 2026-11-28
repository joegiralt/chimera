// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The box of `rect` in `fb`.
fn boxed_rect(
    fb: &Fb,
    (x, y, w, h): (i32, i32, i32, i32),
) -> Vec<embedded_graphics::pixelcolor::Rgb565> {
    (y..y + h)
        .flat_map(|py| (x..x + w).map(move |px| (px, py)))
        .map(|(px, py)| fb.at(px, py))
        .collect()
}

/// On the real path, a composite draws the set values: a different
/// display (modulated) value in the focused slot leaves its box as it was.
#[test]
fn composites_draw_set_values_not_the_animated_ones() {
    let shots = [
        (
            braid_ui(EncoderId::B),
            1,
            (
                theme::BRAID_X,
                theme::BRAID_Y,
                theme::BRAID_W,
                theme::BRAID_H,
            ),
        ),
        (
            rings_ui(EncoderId::A),
            0,
            (
                theme::RINGS_X,
                theme::RINGS_Y,
                theme::RINGS_W,
                theme::RINGS_H,
            ),
        ),
        (
            cube_ui(EncoderId::A),
            0,
            (theme::CUBE_X, theme::CUBE_Y, theme::CUBE_W, theme::CUBE_H),
        ),
    ];
    for (mut ui, slot, rect) in shots {
        assert_eq!(ui.focused_slot(), slot);
        let before = boxed_rect(&render_ui(&ui), rect);
        let v = ui.renderer.anim[slot].current();
        ui.renderer.anim[slot].snap(if v > 0.5 { v - 0.4 } else { v + 0.4 });
        assert_eq!(boxed_rect(&render_ui(&ui), rect), before, "slot {slot}");
    }
}

/// The focus key carries the set value: under a modulation pinned at the
/// top, a CROSSFADER's set value moving still redraws the cap.
#[test]
fn a_crossfader_redraws_when_only_its_set_value_moves() {
    use chimera_core::dsp::algo::params::AlgoParams;
    let morph = ParamAddr::new(BlockRef::Algo, AlgoParams::MORPH);
    let mut ui = UiState::new();
    // INIT's MORPH has no modulation of its own.
    init_part(&mut ui, PartId::ALL[0]);
    feed(&mut ui, Input::press(ButtonId::B2));
    feed(&mut ui, Input::press(ButtonId::B1));
    let ctx = SlotCtx::read(ui.params(), ui.selected_op());
    let slot = (0..6)
        .find(|&i| slot_addr(ui.page_def(), i, &ctx) == Some(morph))
        .expect("ALG holds MORPH");
    feed(&mut ui, Input::turn(SIX[slot], -127));
    feed(&mut ui, Input::turn(SIX[slot], 76));
    // VEL stands in as 1 on the display: a full route pins MORPH at the top.
    let m = &mut ui.project_mut().edit_part(PartId::ALL[0]).sound.mod_state;
    let d = m.push(morph).unwrap();
    m.set_route(ModSource::Vel.index(), d, 127);
    let perf = chimera_core::ui::perf::PerfStats::zero();
    let mut fb = Fb::new();
    for _ in 0..120 {
        ui.update(UiTick::for_test());
        ui.render_dirty_with_scope(&mut fb, &perf, &scope_fixture());
    }
    assert_eq!(ui.renderer.anim[slot].current(), 1.0, "modulated, pinned");
    assert!((ui.renderer.set[slot].current() - 76.0 / 127.0).abs() < 0.01);
    let xf = (
        theme::XF_CX - theme::XF_W / 2,
        theme::ARC_CY - theme::XF_CAP_H / 2,
        theme::XF_W,
        theme::XF_CAP_H,
    );
    let before = boxed_rect(&fb, xf);
    feed(&mut ui, Input::turn(SIX[slot], 26));
    for _ in 0..120 {
        ui.update(UiTick::for_test());
        ui.render_dirty_with_scope(&mut fb, &perf, &scope_fixture());
    }
    assert_eq!(ui.renderer.anim[slot].current(), 1.0, "still pinned");
    assert_ne!(boxed_rect(&fb, xf), before, "the cap moved");
    let mut full = Fb::new();
    ui.render_with_scope(&mut full, &perf, &scope_fixture());
    assert!(fb.px == full.px, "dirty frame matches a full render");
}

/// The wobble's phase stays in 0..τ, smooth, however long the clock runs.
#[test]
fn rings_wobble_phase_wraps_in_f64() {
    let tau = core::f64::consts::TAU;
    for frame in [0, 1, 1000, u32::MAX - 1] {
        let r = Rings::from_set([0.5; 7], None, frame);
        let want = ((frame as f64 * 0.37) % tau) as f32;
        assert_eq!(r.wobble_phase(), want, "{frame}");
        assert!((0.0..core::f32::consts::TAU + 1e-3).contains(&r.wobble_phase()));
    }
}

/// Each composite's params are the specs that carry it, both ways; a
/// CROSSFADER blends a range, never a list of names.
#[test]
fn composite_params_match_their_specs() {
    let ids = [
        CompositeId::ChorusBraid,
        CompositeId::DelayRings,
        CompositeId::Reverb,
    ];
    for b in BlockRef::ALL {
        for s in b.specs() {
            let addr = ParamAddr::new(b, s.id);
            if let FocusGlyph::Composite(id) = s.glyph {
                assert!(
                    id.params().contains(&addr),
                    "{b:?}.{} not in {id:?}",
                    s.ident
                );
            }
            if s.glyph == FocusGlyph::Crossfader {
                assert!(!matches!(s.fmt, ValFmt::Names(_)), "{b:?}.{}", s.ident);
            }
        }
    }
    for id in ids {
        for a in id.params() {
            assert_eq!(a.spec().unwrap().glyph, FocusGlyph::Composite(id), "{a:?}");
        }
    }
}
