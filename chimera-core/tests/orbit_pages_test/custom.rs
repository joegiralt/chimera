// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// CHRD is the progression only: SEGS, DEGREE and PLAY on the top row,
/// A to C, so the focus starts on a real cell; D to F are reserved; KEY,
/// SCALE and BARS are ORB's alone, and EDIT there never opens CUSTOM.
#[test]
fn chrd_is_the_progression_only() {
    use chimera_core::orbit::runner::Capture;
    use chimera_core::ui::block_def::SlotBinding;
    use chimera_hal::EncoderId::F;
    let mut ui = Box::new(crate::screen::stack_ui());
    hold(&mut ui, Seq);
    feed(&mut ui, Input::press(Plus));
    feed(&mut ui, Input::press(Plus));
    assert_eq!(ui.page_def().id, ORBIT_CHRD.id);
    assert_eq!(ui.focused_slot(), 0);
    assert!(
        !matches!(ORBIT_CHRD.params[0].binding, SlotBinding::Empty),
        "the focus starts on SEGS"
    );
    let before = ui.project().orbit().live().chords;
    for e in [D, E, F] {
        feed(&mut ui, Input::turn(e, 3));
        feed(&mut ui, Input::turn(e, -1));
    }
    assert_eq!(
        ui.project().orbit().live().chords,
        before,
        "D to F: nothing"
    );
    assert_eq!(ui.orbit().capture, Capture::Off);
    // SEGS on A, DEGREE on B, PLAY on C.
    feed(&mut ui, Input::turn(A, -1));
    assert_ne!(ui.project().orbit().live().chords.segs, before.segs);
    feed(&mut ui, Input::turn(B, 1));
    assert_ne!(ui.project().orbit().live().chords.degrees, before.degrees);
    feed(&mut ui, Input::turn(C, 1));
    assert!(matches!(ui.orbit().capture, Capture::Segment(_)));

    // SCALE CUSTOM, from ORB: CHRD's EDIT stays.
    ui.project_mut()
        .orbit_mut()
        .live_mut_for_test()
        .chords
        .scale = ScaleKind::Custom;
    tap(&mut ui, Edit);
    assert_eq!(ui.page_def().id, ORBIT_CHRD.id);
}

/// Every set of the 12 round-trips through `OrbitScale`; a file's bit 0
/// is set whatever it says. SCALE's codes are pinned by `orbit_codes_pinned`.
#[test]
fn custom_scale_round_trips() {
    for m in 0..4096u16 {
        let set: Vec<Interval> = (0..12)
            .filter(|i| m >> i & 1 == 1)
            .map(|i| Interval::ALL[i])
            .collect();
        let s = Scale::custom(&set);
        let p = encode_scale(5, s);
        assert_eq!(p[0], 5);
        assert_eq!(u16::from_le_bytes([p[1], p[2]]), m | 1, "{m:#05x}");
        assert_eq!(decode_scale(&p), Some((5, s)), "{m:#05x}");
    }
    let fifth = Scale::custom(&[Interval::FIFTH]);
    assert_eq!(decode_scale(&[2, 0x80, 0x00]), Some((2, fifth)), "root set");
    assert_eq!(
        decode_scale(&[0, 0x00, 0x00]),
        Some((0, Scale::custom(&[])))
    );
    let all = Scale::custom(&Interval::ALL);
    assert_eq!(
        decode_scale(&[0, 0xFF, 0xFF]),
        Some((0, all)),
        "bits past 11"
    );
    assert_eq!(decode_scale(&[0, 0x01]), None, "short");
    assert_eq!(decode_scale(&[0, 0x01, 0x00, 0x00]), None, "long");
}

/// The dirty path redraws what ORBIT's own data moves: the ring in the
/// header, the segment DEGREE edits, the runner's step and segment, the
/// CUSTOM cursor and set, VOICE's bars, NOTES' chips and the chip picked. Each frame matches a full render.
#[test]
fn the_dirty_path_follows_orbit() {
    use chimera_core::ui::perf::PerfStats;
    use chimera_hal::ButtonId::{B1, B2, Mix};
    use chimera_hal::EncoderId::{E, F};
    use screen::{Fb, audio_fixture, orbit_view, render_ui, scope_fixture, settle, ui_for};

    fn frame(ui: &mut UiState, fb: &mut Fb, what: &str) {
        settle(ui);
        ui.render_dirty_with_audio(
            fb,
            &PerfStats::zero(),
            Some(&audio_fixture()),
            &scope_fixture(),
        );
        assert!(fb.px == render_ui(ui).px, "{what}");
    }

    let mut ui = Box::new(ui_for("orbit_rhythm"));
    let mut fb = Fb::new();
    frame(&mut ui, &mut fb, "RHYTHM");
    // Ring 3 has one step: ring 2's eight show the clock move.
    tap(&mut ui, B2);
    frame(&mut ui, &mut fb, "ring 2");
    ui.set_orbit_view(&orbit_view(0.6));
    frame(&mut ui, &mut fb, "a later step");
    tap(&mut ui, B1);
    frame(&mut ui, &mut fb, "ring 1");

    let mut ui = Box::new(ui_for("orbit_chrd"));
    let mut fb = Fb::new();
    frame(&mut ui, &mut fb, "CHRD");
    feed(&mut ui, Input::turn(B, 1).and_held(Mix));
    frame(&mut ui, &mut fb, "segment 4");
    feed(&mut ui, Input::turn(B, -3).and_held(Mix));
    frame(&mut ui, &mut fb, "segment 1, the same degree");
    // Bar 4 of 4: the last segment.
    let mut v = orbit_view(0.8);
    (v.pos.bar, v.seg) = (3, 3);
    ui.set_orbit_view(&v);
    frame(&mut ui, &mut fb, "the last segment playing");
    feed(&mut ui, Input::turn(C, 1));
    frame(&mut ui, &mut fb, "PLAY armed");
    screen::played(&mut ui, 1, &[57, 60, 64]);
    frame(&mut ui, &mut fb, "a chord played in");
    // Segment 4 has segment 1's degree: only PLAY's text tells them apart.
    feed(&mut ui, Input::turn(B, 3).and_held(Mix));
    frame(&mut ui, &mut fb, "segment 4, the same degree, none played");
    screen::played(&mut ui, 2, &[57, 60, 64, 67]);
    feed(&mut ui, Input::turn(B, -3).and_held(Mix));
    frame(&mut ui, &mut fb, "segment 1 again");
    feed(&mut ui, Input::turn(B, 3).and_held(Mix));
    frame(
        &mut ui,
        &mut fb,
        "segment 4, the same degree, another chord",
    );

    let mut ui = Box::new(ui_for("orbit_voice"));
    let mut fb = Fb::new();
    frame(&mut ui, &mut fb, "VOICE");
    feed(&mut ui, Input::turn(B, 10));
    frame(&mut ui, &mut fb, "VEL");
    let mut v = orbit_view(0.6);
    v.rings[2].step = 4;
    ui.set_orbit_view(&v);
    frame(&mut ui, &mut fb, "a later step");

    let mut ui = Box::new(ui_for("orbit_notes_step"));
    let mut fb = Fb::new();
    frame(&mut ui, &mut fb, "NOTES, STEP");
    feed(&mut ui, Input::turn(F, 1).and_held(Mix));
    frame(&mut ui, &mut fb, "the next step picked");
    feed(&mut ui, Input::turn(F, 2));
    frame(&mut ui, &mut fb, "its note");
    feed(&mut ui, Input::turn(E, -1).and_held(Mix));
    frame(&mut ui, &mut fb, "CLEAR down");
    feed(&mut ui, Input::turn(chimera_hal::EncoderId::D, 1));
    frame(&mut ui, &mut fb, "LEARN armed");
    feed(&mut ui, Input::turn(A, 1));
    frame(&mut ui, &mut fb, "POOL");
    ui.set_orbit_view(&orbit_view(0.6));
    frame(&mut ui, &mut fb, "a later step");

    let mut ui = Box::new(ui_for("orbit_custom"));
    let mut fb = Fb::new();
    frame(&mut ui, &mut fb, "CUSTOM");
    feed(&mut ui, Input::turn(A, 1));
    frame(&mut ui, &mut fb, "the cursor");
    feed(&mut ui, Input::turn(B, 1));
    frame(&mut ui, &mut fb, "a note set");
}

/// DEGREE turns from what plays: a degree past a smaller set (left over
/// from a larger one) steps down from the set's last, never stays stuck
/// past it.
#[test]
fn degree_turns_from_the_sets_last() {
    use chimera_core::orbit::chords::ScaleKind;
    use chimera_theory::Degree;
    let mut ui = Box::new(crate::screen::stack_ui());
    hold(&mut ui, Seq);
    feed(&mut ui, Input::press(Plus));
    feed(&mut ui, Input::press(Plus));
    assert_eq!(ui.page_def().id, ORBIT_CHRD.id);
    let c = &mut ui.project_mut().orbit_mut().live_mut_for_test().chords;
    c.scale = ScaleKind::PentatonicMinor;
    c.degrees[0] = Degree::ALL[11];
    feed(&mut ui, Input::turn(B, -1));
    assert_eq!(ui.project().orbit().live().chords.degrees[0], Degree::IV);
    let c = &mut ui.project_mut().orbit_mut().live_mut_for_test().chords;
    c.degrees[0] = Degree::ALL[11];
    feed(&mut ui, Input::turn(B, 1));
    assert_eq!(ui.project().orbit().live().chords.degrees[0], Degree::V);
}

/// EDIT on CUSTOM returns to ORB even when SCALE is named under it (a
/// load or a scene switch changed it), so the page is never a dead end.
#[test]
fn custom_edit_returns_with_scale_named() {
    let mut ui = Box::new(crate::screen::stack_ui());
    hold(&mut ui, Seq);
    feed(&mut ui, Input::turn(C, 9));
    assert_eq!(ui.page_def().id, ORBIT_CUSTOM.id);
    ui.project_mut()
        .orbit_mut()
        .live_mut_for_test()
        .chords
        .scale = ScaleKind::Dorian;
    tap(&mut ui, Edit);
    assert_eq!(ui.page_def().id, ORBIT_ORB.id);
    tap(&mut ui, Edit);
    assert_eq!(
        ui.page_def().id,
        ORBIT_CUSTOM.id,
        "named: CUSTOM all the same"
    );
}

/// EDIT on ORB always opens CUSTOM (ADR 0084): with SCALE named the
/// circle shows its notes and SCALE stays named until a note is toggled;
/// the first toggle makes it CUSTOM from those notes, the toggle applied.
#[test]
fn edit_opens_custom_on_a_named_scale() {
    let mut ui = Box::new(crate::screen::stack_ui());
    let chords = |ui: &UiState| ui.project().orbit().live().chords;
    let page = |ui: &UiState| ui.page_def().id;
    hold(&mut ui, Seq);
    assert_eq!(chords(&ui).scale, ScaleKind::Minor);

    // Down to CUSTOM and back, nothing toggled: SCALE stays MINOR.
    tap(&mut ui, Edit);
    assert_eq!(page(&ui), ORBIT_CUSTOM.id);
    assert_eq!(chords(&ui).set(), Scale::MINOR, "the circle shows MINOR");
    feed(&mut ui, Input::turn(A, 1));
    tap(&mut ui, Edit);
    assert_eq!(page(&ui), ORBIT_ORB.id);
    assert_eq!(chords(&ui).scale, ScaleKind::Minor);
    // SEQ is up: back to ORB too.
    tap(&mut ui, Edit);
    assert_eq!(page(&ui), ORBIT_CUSTOM.id);
    tap(&mut ui, Seq);
    assert_eq!(page(&ui), ORBIT_ORB.id);
    assert_eq!(chords(&ui).scale, ScaleKind::Minor);

    // A note already out, turned left: no toggle, still MINOR.
    tap(&mut ui, Edit);
    assert_eq!(ui.orbit().cursor, 1);
    feed(&mut ui, Input::turn(B, -1));
    assert_eq!(chords(&ui).scale, ScaleKind::Minor);

    // The first toggle: CUSTOM, MINOR's other eleven kept, the minor
    // second in; on `live` and its slot alike.
    feed(&mut ui, Input::turn(B, 1));
    let want = Scale::MINOR.toggle(Interval::ALL[1]);
    assert_eq!(chords(&ui).scale, ScaleKind::Custom);
    assert_eq!(chords(&ui).custom, want);
    let slot = ui.project().orbit().current();
    assert_eq!(ui.project().orbit().scene(slot).chords.custom, want);
    assert_eq!(page(&ui), ORBIT_CUSTOM.id);
    tap(&mut ui, Edit);
    assert_eq!(page(&ui), ORBIT_ORB.id);

    // The screen: `orbit_custom_named` in `screen_golden_test`.
    let ui = screen::ui_for("orbit_custom_named");
    assert_eq!(page(&ui), ORBIT_CUSTOM.id);
    assert_eq!(chords(&ui).scale, ScaleKind::Minor);
}
