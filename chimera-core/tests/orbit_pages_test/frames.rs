// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// ORB's B to E are KEY, SCALE, BARS and SCENE (ADR 0079): KEY, SCALE
/// and BARS live there alone; SCENE does what SCN's does, its queue and
/// cancel included.
#[test]
fn orb_owns_the_songs_frame() {
    let fresh = || {
        let mut ui = Box::new(crate::screen::stack_ui());
        hold(&mut ui, Seq);
        ui
    };
    let chords = |ui: &UiState| ui.project().orbit().live().chords;
    let mut ui = fresh();
    let c0 = chords(&ui);
    feed(&mut ui, Input::turn(B, 2));
    assert_ne!(chords(&ui).tonic, c0.tonic, "B: KEY");
    assert_eq!((chords(&ui).scale, chords(&ui).bars), (c0.scale, c0.bars));
    let c1 = chords(&ui);
    feed(&mut ui, Input::turn(C, 1));
    assert_ne!(chords(&ui).scale, c1.scale, "C: SCALE");
    assert_eq!((chords(&ui).tonic, chords(&ui).bars), (c1.tonic, c1.bars));
    let c2 = chords(&ui);
    feed(&mut ui, Input::turn(D, 1));
    assert_ne!(chords(&ui).bars, c2.bars, "D: BARS");
    assert_eq!((chords(&ui).tonic, chords(&ui).scale), (c2.tonic, c2.scale));
    assert_eq!(ui.page_def().id, ORBIT_ORB.id);

    // E: SCENE, turn for turn as on SCN.
    let state = |ui: &UiState| ui.project().orbit().queued();
    let (mut on_orb, mut on_scn) = (fresh(), fresh());
    for _ in 0..3 {
        feed(&mut on_scn, Input::press(Plus));
    }
    for t in [1, 2, -1, -9] {
        feed(&mut on_orb, Input::turn(E, t));
        feed(&mut on_scn, Input::turn(A, t));
        assert_eq!(state(&on_orb), state(&on_scn), "E by {t}");
    }
    let mut ui = fresh();
    feed(&mut ui, Input::turn(E, 1));
    assert!(state(&ui).is_some(), "SCENE queued");
    feed(&mut ui, Input::turn(E, -1));
    assert_eq!(state(&ui), None, "and cancelled");
}

/// Review Focus 2: CLEAR down turned once a frame while ORBIT runs rolls
/// new dice every turn, and the runner plays the last roll.
#[test]
fn clear_down_rolls_new_dice_through_the_runner() {
    use chimera_hal::ButtonId::Mix;
    let mut ui = Box::new(crate::screen::stack_ui());
    to_notes(&mut ui, 2);
    let mut rig = screen::ShellRig::new(ui);
    rig.b6();
    rig.until(|v| v.running);
    let mut pools = Vec::new();
    for _ in 0..10 {
        rig.frame(Input::turn(E, -1).and_held(Mix), 1);
        let p = sel_ring(&rig.ui).ring.pool;
        assert!(!pools.contains(&p), "new dice each turn");
        pools.push(p);
    }
    rig.idle(1);
    assert_eq!(
        rig.view().rings[1].pool,
        pools[9],
        "the runner plays the last"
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

/// ORB's RING cell names the ring's Part (ADR 0084): NEW puts rings 3
/// and 4 on Part 3.
#[test]
fn ring_cell_names_its_part() {
    use chimera_core::orbit::RingIdx;
    use chimera_core::ui::orbit::OrbitCell;
    use chimera_core::ui::orbit::draw::{OrbitFrame, cell_text};
    let mut ui = Box::new(crate::screen::stack_ui());
    hold(&mut ui, Seq);
    let f = OrbitFrame::new(ui.project().orbit(), ui.orbit());
    let text = |r: usize| {
        cell_text(OrbitCell::Ring, &f, RingIdx::ALL[r])
            .as_str()
            .to_owned()
    };
    assert_eq!(text(0), "1 › P1");
    assert_eq!(text(2), "3 › P3");
    assert_eq!(text(3), "4 › P3");
}

/// A TARGET change redraws ORB: its circle's labels and the RING cell.
#[test]
fn a_target_change_redraws_orb() {
    use chimera_core::orbit::scene::Target;
    use chimera_core::project::PartId;
    use chimera_core::ui::region::RegionKind;
    let mut ui = Box::new(screen::ui_for("orbit_orb"));
    let mut fb = screen::Fb::new();
    let perf = chimera_core::ui::perf::PerfStats::zero();
    ui.render_dirty_with_scope(&mut fb, &perf, &screen::scope_fixture());
    let keys = |ui: &UiState| {
        (
            ui.drawn_key(RegionKind::Viz),
            ui.drawn_key(RegionKind::Cells),
        )
    };
    let before = keys(&ui);
    let ring = ui.location().orbit().unwrap().ring().get() as usize;
    ui.project_mut().orbit_mut().live_mut_for_test().rings[ring].target =
        Target::Part(PartId::ALL[5]);
    screen::settle(&mut ui);
    ui.render_dirty_with_scope(&mut fb, &perf, &screen::scope_fixture());
    let after = keys(&ui);
    assert_ne!(after.0, before.0, "the circle redraws");
    assert_ne!(after.1, before.1, "the RING cell redraws");
}

/// private #961: NOTE turned through an octave, sharps and naturals, redraws its
/// own chip alone: the others keep their font, and none falls to a pitch
/// mark. A STEP ring's picked step stays put under any turn.
#[test]
fn a_note_turn_changes_only_its_chip() {
    use chimera_core::orbit::ring::NoteMode;
    use chimera_core::orbit::walk::Pool;
    use chimera_core::ui::draw::text_width;
    use chimera_core::ui::orbit::draw::{CHIPS_SHOWN, NOTE_H, NOTE_TOP, chip_font};
    use chimera_hal::ButtonId::Mix;
    use chimera_hal::EncoderId::F;
    use chimera_theory::Note;

    // Any number of chips on show: a font, and every name from C0 fits it.
    for n in 1..=CHIPS_SHOWN as i32 {
        let cw = (theme::VIZ_RIGHT - theme::VIZ_LEFT + 4) / n - 4;
        let font = chip_font(cw).unwrap_or_else(|| panic!("{n} chips: no font"));
        for note in (12..=127).filter_map(Note::new) {
            assert!(
                text_width(font, &note.to_string(), 0) <= cw - 2,
                "{n} chips, {note}"
            );
        }
    }

    let mut ui = Box::new(crate::screen::stack_ui());
    to_notes(&mut ui, 3);
    let r = ui.location().orbit().unwrap().ring().get() as usize;
    let notes = [48, 50, 52, 53, 55, 57, 59, 72].map(|n| Note::new(n).unwrap());
    ui.project_mut().orbit_mut().live_mut_for_test().rings[r]
        .ring
        .pool = Pool::new(&notes).unwrap();
    feed(&mut ui, Input::turn(F, 9).and_held(Mix));
    assert_eq!(ui.orbit().chip, 7);
    let slot = (theme::VIZ_RIGHT - theme::VIZ_LEFT + 4) as f32 / 8.0;
    let last = theme::VIZ_LEFT + (slot * 7.0).round() as i32;
    let others = |ui: &UiState| {
        let fb = screen::render_ui(ui);
        (NOTE_TOP..NOTE_TOP + NOTE_H)
            .flat_map(|y| (theme::VIZ_LEFT..last).map(move |x| (x, y)))
            .map(|(x, y)| fb.at(x, y))
            .collect::<Vec<_>>()
    };
    // Its own chip's ink: a name, never the 2 px pitch mark.
    let rows = |ui: &UiState| {
        let fb = screen::render_ui(ui);
        (NOTE_TOP + 4..NOTE_TOP + NOTE_H - 4)
            .filter(|&y| (last + 2..last + 21).any(|x| fb.at(x, y) == theme::INK))
            .count()
    };
    let before = others(&ui);
    for _ in 0..12 {
        feed(&mut ui, Input::turn(F, 1));
        assert_eq!(ui.orbit().chip, 7);
        let note = sel_ring(&ui).chip(7);
        assert!(others(&ui) == before, "{note}: the other chips redrawn");
        assert!(rows(&ui) > 2, "{note}: a pitch mark");
    }

    // STEP: the picked step is NOTE's, however far it turns.
    use chimera_core::orbit::euclid::{Fill, Steps};
    let ring = &mut ui.project_mut().orbit_mut().live_mut_for_test().rings[r].ring;
    *ring = ring.with_fill(Fill::new(Steps::new(16).unwrap(), 5, 0).unwrap());
    ring.mode = NoteMode::Step;
    feed(&mut ui, Input::turn(F, -9).and_held(Mix));
    feed(&mut ui, Input::turn(F, 2).and_held(Mix));
    for d in [1, -1, 10, -10, 127, -127, 5] {
        feed(&mut ui, Input::turn(F, d));
        assert_eq!(ui.orbit().chip, 2, "turn {d}");
    }
}
