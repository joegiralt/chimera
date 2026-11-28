// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// RING · VOICE and RING · NOTES: each cell's label, range and format,
/// and the goldens (`orbit_voice`, `orbit_notes`, `orbit_notes_step` in
/// `screen_golden_test`): gates as bars, an accent taller in INK2, the
/// pool as chips, the selected one outlined.
#[test]
fn voice_and_notes_pages() {
    use chimera_core::block::ValFmt;
    use chimera_core::orbit::scene::SceneRing;
    use chimera_core::ui::block_def::SlotBinding;
    use chimera_core::ui::orbit::draw::{OrbitFrame, cell_text};
    use chimera_core::ui::orbit::{ORBIT_NOTES, ORBIT_VOICE, OrbitCell};
    use chimera_hal::ButtonId::Mix;
    use chimera_hal::EncoderId::{D, F};

    let ring = |id| SlotBinding::SelectedRing(id);
    let voice = [
        (ring(SceneRing::GATE), "GATE", 0.0, 100.0),
        (ring(SceneRing::VEL), "VEL", 1.0, 127.0),
        (ring(SceneRing::ACCENT), "ACCENT", 0.0, 32.0),
        (ring(SceneRing::OCTAVE), "OCTAVE", 0.0, 8.0),
        (ring(SceneRing::RANGE), "RANGE", 0.0, 3.0),
        (ring(SceneRing::SNAP), "SNAP", 0.0, 1.0),
    ];
    for (slot, (binding, label, min, max)) in ORBIT_VOICE.params.iter().zip(voice) {
        assert_eq!(slot.binding, binding, "{label}");
        let s = slot.spec().unwrap();
        assert_eq!((slot.label(), s.min, s.max), (label, min, max));
        assert_eq!(slot.format(), s.fmt, "{label}");
    }
    let notes = [
        (ring(SceneRing::MODE), "MODE", 0.0, 1.0),
        (ring(SceneRing::WALK), "WALK", 0.0, 3.0),
        (ring(SceneRing::TARGET), "TARGET", 0.0, 5.0),
    ];
    for (slot, (binding, label, min, max)) in ORBIT_NOTES.params.iter().zip(notes) {
        assert_eq!(slot.binding, binding, "{label}");
        let s = slot.spec().unwrap();
        assert_eq!((slot.label(), s.min, s.max), (label, min, max));
    }
    let cells = [OrbitCell::Learn, OrbitCell::Clear, OrbitCell::Note];
    for (slot, cell) in ORBIT_NOTES.params[3..].iter().zip(cells) {
        assert_eq!(slot.binding, SlotBinding::Orbit(cell));
    }
    assert_eq!(
        cells.map(OrbitCell::label),
        ["LEARN", "CLEAR", "NOTE"],
        "the cells' labels"
    );
    assert_eq!(OrbitCell::Note.fmt(), ValFmt::Int(127));

    // The cells' text on ring 2's NOTES: its pool [69, 72, 76].
    let mut ui = Box::new(crate::screen::stack_ui());
    to_notes(&mut ui, 2);
    let text = |ui: &UiState, c: OrbitCell| {
        let f = OrbitFrame::new(ui.project().orbit(), ui.orbit());
        cell_text(c, &f, ui.location().orbit().unwrap().ring())
            .as_str()
            .to_string()
    };
    assert_eq!(text(&ui, OrbitCell::Note), "A4");
    assert_eq!(text(&ui, OrbitCell::Learn), "OFF");
    assert_eq!(text(&ui, OrbitCell::Clear), "C4 / RND");
    // MIX + NOTE picks the chip, clamped to the pool.
    feed(&mut ui, Input::turn(F, 1).and_held(Mix));
    assert_eq!(text(&ui, OrbitCell::Note), "C5");
    feed(&mut ui, Input::turn(F, 9).and_held(Mix));
    assert_eq!(text(&ui, OrbitCell::Note), "E5");
    // NOTE runs C-1 to G9, a semitone a detent; the pool re-sorts under
    // it and the chip follows its note.
    feed(&mut ui, Input::turn(F, 127));
    assert_eq!(text(&ui, OrbitCell::Note), "G9");
    feed(&mut ui, Input::turn(F, -127));
    feed(&mut ui, Input::turn(F, -127));
    assert_eq!(text(&ui, OrbitCell::Note), "C-1");
    let pool = sel_ring(&ui).ring.pool;
    assert_eq!(
        pool.notes().iter().map(|n| n.get()).collect::<Vec<_>>(),
        [0, 69, 72]
    );
    // LEARN arms a capture (orbit_capture_test) and edits nothing.
    let before = sel_ring(&ui);
    feed(&mut ui, Input::turn(D, 3));
    assert_eq!(sel_ring(&ui), before);
    assert_eq!(text(&ui, OrbitCell::Learn), "ON");
    feed(&mut ui, Input::turn(D, -1));
    assert_eq!(text(&ui, OrbitCell::Learn), "OFF");
    // OCTAVE 3 names CLEAR's C.
    let r = ui.location().orbit().unwrap().ring();
    ui.project_mut().orbit_mut().live_mut_for_test().rings[r.get() as usize]
        .ring
        .octave = chimera_core::orbit::ring::Octave::new(3).unwrap();
    assert_eq!(text(&ui, OrbitCell::Clear), "C3 / RND");

    // The goldens. VOICE: E(5,8), two accents, GATE 60, VEL 90, step 2
    // under the clock. A hit a bar, an accent taller (VEL + 30) in INK2;
    // a rest none.
    let ui = screen::ui_for("orbit_voice");
    assert_eq!(ui.page_def().id, ORBIT_VOICE.id);
    let fb = render("orbit_voice");
    let ring = sel_ring(&ui).ring;
    let mask = ring.hits_mask();
    assert_eq!((mask.steps().get(), mask.hits(), ring.accent()), (8, 5, 2));
    let accented = chimera_core::orbit::euclid::accents(mask, ring.accent());
    let base = theme::VIZ_BAND_BOTTOM - 6;
    let w = (theme::VIZ_RIGHT - theme::VIZ_LEFT) / 8;
    let (low, high) = (base - 2, base - 33);
    for i in (0..8).filter(|&i| i != 2) {
        let x = theme::VIZ_LEFT + w * i as i32 + 4;
        let want = match (mask.is_hit(i), accented.is_hit(i)) {
            (true, true) => (theme::INK2, theme::INK2),
            (true, false) => (theme::ACCENT, theme::BG),
            (false, _) => (theme::BG, theme::BG),
        };
        assert_eq!((fb.at(x, low), fb.at(x, high)), want, "step {i}");
    }
    assert!(accented.hits() == 2 && mask.is_hit(2) && !accented.is_hit(2));
    let x = theme::VIZ_LEFT + w * 2 + 4;
    assert_eq!(fb.at(x, low), theme::INK, "the clock's step");
    // GATE 60 %: a bar ends about 60 % into its step.
    let x0 = theme::VIZ_LEFT + 1;
    assert_eq!(fb.at(x0 + 14, low), theme::INK2);
    assert_eq!(fb.at(x0 + 16, low), theme::BG);

    // NOTES: eight chips, the sixth outlined in INK2.
    let ui = screen::ui_for("orbit_notes");
    assert_eq!(ui.page_def().id, ORBIT_NOTES.id);
    assert_eq!(ui.orbit().chip, 5);
    let fb = render("orbit_notes");
    // Laid at fractional x: chip i at a slot of (216 + 4) / 8.
    let slot = (theme::VIZ_RIGHT - theme::VIZ_LEFT + 4) as f32 / 8.0;
    let y = theme::VIZ_BAND_TOP + 18 + 17;
    for i in 0..8 {
        let x = theme::VIZ_LEFT + (slot * i as f32).round() as i32;
        let want = if i == 5 {
            theme::INK2
        } else {
            theme::ACCENT_SOFT
        };
        assert_eq!(fb.at(x, y), want, "chip {i}");
    }
    let ui = screen::ui_for("orbit_notes_step");
    assert_eq!(ui.page_def().id, ORBIT_NOTES.id);
    assert_eq!(
        sel_ring(&ui).ring.mode,
        chimera_core::orbit::ring::NoteMode::Step
    );
}
