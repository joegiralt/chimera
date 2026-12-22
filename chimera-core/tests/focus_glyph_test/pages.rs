// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn glyph_arc_page_drives_the_arc() {
    let mut ui = UiState::new();
    to_demo(&mut ui, &reg::DEMO_GLYPH_ARC);
    settle(&mut ui);
    let before = render_ui(&ui);
    assert_eq!(before.oob, 0);
    let key = focus_key(&mut ui);
    // Real ARC params, no override.
    let reso = ParamAddr::new(
        BlockRef::Filter,
        chimera_core::params::FilterParams::RESONANCE,
    );
    let pan_addr = ParamAddr::new(BlockRef::Out, OutParams::PAN);
    let ctx = SlotCtx::read(ui.params(), ui.selected_op());
    for (slot, addr) in [(0, reso), (1, pan_addr)] {
        assert_eq!(view(ui.page_def(), slot, &ctx).addr(), Some(addr));
        assert_eq!(addr.spec().unwrap().glyph, FocusGlyph::Arc);
    }
    let (vol, pan) = (ui.params().filter.resonance, ui.params().out.pan);

    // Encoder a: the unipolar value.
    feed(&mut ui, Input::turn(EncoderId::A, 20));
    settle(&mut ui);
    assert_eq!(ui.focused_slot(), 0);
    assert_ne!(ui.params().filter.resonance, vol);
    let uni_key = focus_key(&mut ui);
    assert_ne!(uni_key, key);
    let uni = render_ui(&ui);
    assert_ne!(uni.hash(), before.hash());

    // Encoder b: the bipolar arc.
    feed(&mut ui, Input::turn(EncoderId::B, -10));
    settle(&mut ui);
    assert_eq!(ui.focused_slot(), 1);
    assert_ne!(ui.params().out.pan, pan);
    assert_ne!(focus_key(&mut ui), uni_key);
    let def = ui.page_def();
    let ctx = SlotCtx::read(ui.params(), ui.selected_op());
    assert!(view(def, 1, &ctx).fmt().is_bipolar());
    assert!(!view(def, 0, &ctx).fmt().is_bipolar());
    let bi = render_ui(&ui);
    assert_eq!(bi.oob, 0);
    assert_ne!(bi.hash(), uni.hash());
}

#[test]
fn glyph_none_page_steps_words_across_the_whole_band() {
    let mut ui = UiState::new();
    // MODEL is MODAL's: only a MODAL Sound holds it (ADR 0413).
    load_init(&mut ui, chimera_core::params::EngineType::Modal);
    to_demo(&mut ui, &reg::DEMO_GLYPH_NONE);
    // MODEL's own spec carries NONE.
    let model = ParamAddr::new(BlockRef::Modal, ModalParams::MODE);
    assert_eq!(model.spec().unwrap().glyph, FocusGlyph::None);
    feed(&mut ui, Input::turn(EncoderId::A, -127));
    for (i, word) in MODEL_NAMES.iter().enumerate() {
        if i > 0 {
            feed(&mut ui, Input::turn(EncoderId::A, 1));
        }
        settle(&mut ui);
        assert_eq!(ui.params().modal().mode as usize, i, "{word}");
        let fb = render_ui(&ui);
        assert_eq!(fb.oob, 0, "{word}");
        assert_eq!(arc_top(&fb), theme::BG, "{word}: no gauge");
        let right = theme::FOCUS_VALUE_X + draw::text_width(&theme::FONT_FOCUS, word, 0);
        assert!(right <= theme::SCREEN_W - theme::MARGIN_X, "{word} fits");
    }
    // For contrast, an ARC page draws its track there.
    let mut arc = UiState::new();
    to_demo(&mut arc, &reg::DEMO_GLYPH_ARC);
    settle(&mut arc);
    assert_ne!(arc_top(&render_ui(&arc)), theme::BG);
}

/// The switch's knob centre at `on` (0 off, 1 on).
fn knob_x(on: i32) -> i32 {
    let x0 = theme::SWITCH_CX - theme::SWITCH_W / 2 + theme::SWITCH_H / 2;
    x0 + on * (theme::SWITCH_W - theme::SWITCH_H)
}

#[test]
fn glyph_switch_page_flips_a_real_two_state_param() {
    use chimera_core::ui::theme_settings::ThemeSettings;
    let mut ui = UiState::new();
    to_demo(&mut ui, &reg::DEMO_GLYPH_SWITCH);
    // THEME HINTS' own spec carries SWITCH.
    let hints = ParamAddr::new(BlockRef::Theme, ThemeSettings::HINTS);
    assert_eq!(hints.spec().unwrap().glyph, FocusGlyph::Switch);
    let hints_on = |ui: &UiState| ui.renderer.set[0].target();

    // It reads as THEME shows it: OFF / ON.
    let ctx = SlotCtx::read(ui.params(), ui.selected_op());
    let v = view(ui.page_def(), 0, &ctx);
    assert_eq!(v.addr(), Some(hints));
    assert_eq!(v.fmt(), ValFmt::Names(&["OFF", "ON"]));

    feed(&mut ui, Input::turn(EncoderId::A, -1));
    settle(&mut ui);
    assert_eq!(hints_on(&ui), 0.0);
    let off = render_ui(&ui);
    assert_eq!(off.oob, 0);
    assert_eq!(arc_top(&off), theme::BG, "no arc");
    assert_eq!(
        off.at(knob_x(0), theme::ARC_CY),
        theme::MID,
        "knob left, off"
    );
    assert_eq!(off.at(knob_x(1), theme::ARC_CY), theme::FAINT, "track");

    feed(&mut ui, Input::turn(EncoderId::A, 1));
    // Eased: one frame in, the knob is on its way.
    ui.update(UiTick::for_test());
    assert_eq!(hints_on(&ui), 1.0);
    let t = ui.renderer.anim[0].current();
    assert!(t > 0.0 && t < 1.0, "eased: {t}");
    settle(&mut ui);
    let on = render_ui(&ui);
    assert_eq!(
        on.at(knob_x(1), theme::ARC_CY),
        theme::INK,
        "knob right, on"
    );
    assert_eq!(on.at(knob_x(0), theme::ARC_CY), theme::ACCENT, "lit track");
}

/// The bar at NORMAL, the size these render at.
const LEVEL_BOTTOM: i32 = theme::LEVEL_BOTTOM_NORMAL;
const LEVEL_TOP: i32 = 2 * theme::ARC_CY - LEVEL_BOTTOM;

/// Tick `i` of `n` on the level bar, bottom (0) to top: where the
/// handle's centre sits at that step.
fn tick_y(i: i32, n: i32) -> i32 {
    let travel = LEVEL_BOTTOM - LEVEL_TOP - theme::LEVEL_W;
    LEVEL_BOTTOM - theme::LEVEL_W / 2 - i * travel / (n - 1)
}

#[test]
fn glyph_level_page_drives_a_level_and_a_stepped_value() {
    let mut ui = UiState::new();
    to_demo(&mut ui, &reg::DEMO_GLYPH_LEVEL);
    // Both specs carry LEVEL BAR.
    let vol = ParamAddr::new(BlockRef::Out, OutParams::VOLUME);
    let fdbk = ParamAddr::new(BlockRef::AlgoOp(Op::A), AlgoOpParams::FEEDBACK);
    assert_eq!(vol.spec().unwrap().glyph, FocusGlyph::LevelBar);
    assert_eq!(fdbk.spec().unwrap().glyph, FocusGlyph::LevelBar);
    let ctx = SlotCtx::read(ui.params(), ui.selected_op());
    assert_eq!(view(ui.page_def(), 0, &ctx).addr(), Some(vol));
    assert_eq!(view(ui.page_def(), 1, &ctx).addr(), Some(fdbk));
    let (x, tick_x) = (theme::LEVEL_X, theme::LEVEL_TICK_X);

    // a, low: lit at the bottom only.
    feed(&mut ui, Input::turn(EncoderId::A, -127));
    settle(&mut ui);
    let low = render_ui(&ui);
    assert_eq!(low.oob, 0);
    assert_eq!(arc_top(&low), theme::BG, "no arc");
    assert_eq!(low.at(x, LEVEL_BOTTOM - 2), theme::ACCENT);
    assert_eq!(low.at(x, LEVEL_TOP + 2), theme::FAINT);

    // a, high: lit to the top; eased on the way.
    feed(&mut ui, Input::turn(EncoderId::A, 127));
    ui.update(UiTick::for_test());
    let t = ui.renderer.anim[0].current();
    assert!(t > 0.0 && t < 1.0, "eased: {t}");
    settle(&mut ui);
    let high = render_ui(&ui);
    assert_eq!(high.at(x, LEVEL_TOP + 2), theme::ACCENT);
    // A continuous level: eight ticks.
    for i in 0..8 {
        assert_ne!(high.at(tick_x, tick_y(i, 8)), theme::BG, "tick {i}");
    }

    // b: FDBK, 0.0..7.0 in tenths, a tick per whole step; at 3.0 the
    // handle sits on tick 3.
    feed(&mut ui, Input::turn(EncoderId::B, -127));
    feed(&mut ui, Input::turn(EncoderId::B, 30));
    settle(&mut ui);
    assert_eq!(ui.focused_slot(), 1);
    let b = render_ui(&ui);
    for i in 0..8 {
        assert_ne!(b.at(tick_x, tick_y(i, 8)), theme::BG, "tick {i}");
    }
    assert_eq!(b.at(tick_x, (tick_y(0, 8) + tick_y(1, 8)) / 2), theme::BG);
    assert_eq!(
        b.at(x + theme::LEVEL_W - 1, tick_y(3, 8)),
        theme::ACCENT,
        "handle"
    );
    assert_eq!(b.at(x, tick_y(5, 8)), theme::FAINT, "track above");
}

/// The crossfader's cap centre at `v` (0 left, 1 right).
fn cap_x(v: f32) -> i32 {
    let x0 = theme::XF_CX - theme::XF_W / 2 + theme::XF_CAP_W / 2;
    x0 + (v * (theme::XF_W - theme::XF_CAP_W) as f32).round() as i32
}

fn to_xf(ui: &mut UiState) {
    to_demo(ui, &reg::DEMO_GLYPH_XF);
}

/// GLYPH: STAFF. the notehead sits on the middle line at 0, a step
/// (half a gap) a whole tone, an octave 7 steps up (and down, a pixel a
/// step past the knee); the number carries
/// the value. `SCREEN_DUMP` writes each as `glyph_staff_<semis>`.
#[test]
fn glyph_staff_page_moves_the_note() {
    use chimera_core::dsp::algo::params::AlgoParams;
    let mut ui = UiState::new();
    to_demo(&mut ui, &reg::DEMO_GLYPH_STAFF);
    let trnsp = ParamAddr::new(BlockRef::Algo, AlgoParams::TRANSPOSE);
    let ctx = SlotCtx::read(ui.params(), ui.selected_op());
    assert_eq!(view(ui.page_def(), 0, &ctx).addr(), Some(trnsp));
    let note_y = |step: i32| {
        chimera_core::ui::components::staff_row(theme::ARC_CY - step * theme::STAFF_STEP)
    };
    for (semis, step) in [
        (0i8, 0),
        (1, 0),
        (-1, -1),
        (-2, -1),
        (6, 3),
        (7, 4),
        (12, 7),
        (-12, -7),
        (19, 4),
    ] {
        feed(&mut ui, Input::turn(EncoderId::A, -127));
        feed(&mut ui, Input::turn(EncoderId::A, 24 + semis));
        settle(&mut ui);
        assert_eq!(ui.params().algo().transpose, semis, "{semis}");
        let fb = render_ui(&ui);
        fb.dump(&format!("glyph_staff_{semis}"));
        assert_eq!(fb.oob, 0);
        assert_eq!(arc_top(&fb), theme::BG, "no arc");
        let y = note_y(step);
        assert_eq!(fb.at(theme::STAFF_NOTE_X, y), theme::ACCENT, "{semis}");
        // The notehead alone at its height: none an octave away.
        let other = note_y(if step > 0 { step - 7 } else { step + 7 });
        if step != 0 {
            assert_ne!(fb.at(theme::STAFF_NOTE_X, other), theme::ACCENT, "{semis}");
        }
    }
}

#[test]
fn glyph_crossfader_page_slides_left_centre_right() {
    use chimera_core::dsp::algo::params::AlgoParams;
    use chimera_core::dsp::voice_fx::params::VoiceFxParams;
    let mut ui = UiState::new();
    // INIT's MORPH, which the walk below starts from.
    init_part(&mut ui, PartId::ALL[0]);
    to_xf(&mut ui);
    // Both specs carry CROSSFADER.
    let morph = ParamAddr::new(BlockRef::Algo, AlgoParams::MORPH);
    let mix = ParamAddr::new(BlockRef::VoiceFx, VoiceFxParams::MIX);
    assert_eq!(morph.spec().unwrap().glyph, FocusGlyph::Crossfader);
    assert_eq!(mix.spec().unwrap().glyph, FocusGlyph::Crossfader);
    let ctx = SlotCtx::read(ui.params(), ui.selected_op());
    assert_eq!(view(ui.page_def(), 0, &ctx).addr(), Some(morph));
    assert_eq!(view(ui.page_def(), 1, &ctx).addr(), Some(mix));
    assert!(!Gauge::Crossfader { value: 0.5 }.animates());

    let y = theme::ARC_CY - theme::XF_CAP_H / 2 + 2;
    for (ticks, v) in [(0i8, 0.0f32), (64, 64.0 / 127.0), (127, 1.0)] {
        feed(&mut ui, Input::turn(EncoderId::A, -127));
        feed(&mut ui, Input::turn(EncoderId::A, ticks));
        settle(&mut ui);
        let fb = render_ui(&ui);
        assert_eq!(fb.oob, 0);
        assert_eq!(arc_top(&fb), theme::BG, "no arc");
        assert_eq!(fb.at(cap_x(v), y), theme::ACCENT, "cap at {v}");
        // Only the cap rises that high: nothing at the far end.
        let other = if v < 0.5 { cap_x(1.0) } else { cap_x(0.0) };
        assert_eq!(fb.at(other, y), theme::BG, "{v}");
    }
}

/// The crossfader draws the set value: an LFO on MORPH moves its cell's
/// value, never the cap.
#[test]
fn crossfader_ignores_modulation() {
    let mut ui = UiState::new();
    to_xf(&mut ui);
    feed(&mut ui, Input::turn(EncoderId::A, -127));
    feed(&mut ui, Input::turn(EncoderId::A, 64));
    let morph = ParamAddr::new(
        BlockRef::Algo,
        chimera_core::dsp::algo::params::AlgoParams::MORPH,
    );
    let m = &mut ui.project_mut().edit_part(PartId::ALL[0]).sound.mod_state;
    let d = m.push(morph).unwrap();
    m.set_route(ModSource::Lfo1.index(), d, 127);
    settle(&mut ui);
    let cap = |fb: &Fb| -> Vec<_> {
        let x0 = theme::XF_CX - theme::XF_W / 2;
        let y0 = theme::ARC_CY - theme::XF_CAP_H / 2;
        (x0..x0 + theme::XF_W)
            .flat_map(|x| (y0..y0 + theme::XF_CAP_H).map(move |y| (x, y)))
            .map(|(x, y)| fb.at(x, y))
            .collect()
    };
    let first = cap(&render_ui(&ui));
    let mut moved = false;
    for _ in 0..40 {
        ui.update(UiTick::for_test());
        moved |= (ui.renderer.anim[0].current() - ui.renderer.set[0].current()).abs() > 0.01;
        assert_eq!(cap(&render_ui(&ui)), first);
    }
    assert!(moved, "the LFO moves the cell");
}
