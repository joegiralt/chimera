// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// SAVE defaults to the playing scene again after a switch lands, and
/// after a load.
#[test]
fn save_follows_the_playing_scene() {
    use chimera_core::ui::orbit::OrbitUi;
    let mut ui = in_orbit();
    to_scn(&mut ui);
    feed(&mut ui, Input::turn(B, 4));
    assert_eq!(ui.orbit().save_slot(ui.project().orbit()), S[4]);
    feed(&mut ui, Input::turn(A, 2));
    let v = OrbitView {
        playing: S[2],
        acked: ui.orbit().log().head(),
        ..OrbitView::default()
    };
    ui.set_orbit_view(&v);
    assert_eq!(ui.orbit().save_slot(ui.project().orbit()), S[2]);

    let mut o = OrbitUi::new();
    o.save = Some(S[4]);
    let mut song = chimera_core::orbit::scene::OrbitSong::NEW;
    o.loaded(1, &mut song);
    assert_eq!(o.save, None);
}

/// 20 loops of MUTATE, SCN's SAVE on the playing slot, a switch away and
/// back: the slot plays the drift as it was saved.
#[test]
fn save_captures_the_drift() {
    let mut ui = in_orbit();
    for r in &mut ui.project_mut().orbit_mut().live_mut_for_test().rings {
        r.set(SceneRing::MUTATE, 100.0);
    }
    let init = scene_drift(ui.project().orbit().live());
    let mut rig = ShellRig::new(ui);
    rig.b6();
    rig.until(|v| v.loops >= 20);
    rig.idle(1);
    to_scn(&mut rig.ui);
    save_to(&mut rig.ui, 1);
    assert_eq!(toast(&mut rig.ui), "SCENE 1 SAVED");
    let saved = slot(&rig.ui, 0);
    assert_ne!(scene_drift(&saved), init, "20 loops drift");
    assert_eq!(saved.chords, rig.ui.project().orbit().live().chords);

    to_scn(&mut rig.ui);
    rig.frame(Input::turn(A, 1), 1);
    rig.until(|v| v.playing == S[1] && v.cue.is_none());
    rig.frame(Input::turn(A, -1), 1);
    let loops = rig.view().loops;
    rig.until(|v| v.loops != loops);
    let v = rig.view();
    assert_eq!((v.playing, v.cue), (S[0], None));
    assert_eq!(drift(&v), scene_drift(&saved), "the slot plays its drift");
}

/// While a switch is queued, SCN's SAVE is refused, and says so:
/// `live` is the queued scene's.
#[test]
fn save_while_queued_is_refused() {
    let mut ui = in_orbit();
    to_scn(&mut ui);
    let before: Vec<Scene> = (0..8).map(|n| slot(&ui, n)).collect();
    feed(&mut ui, Input::turn(A, 1));
    assert_eq!(ui.project().orbit().queued(), Some(S[1]));
    edit_live(&mut ui, PitchClass::E);
    save_to(&mut ui, 1);
    assert_eq!(toast(&mut ui), "SWITCH PENDING");
    save_to(&mut ui, 6);
    assert_eq!(toast(&mut ui), "SWITCH PENDING");
    assert!(!ui.prompt_open());
    let after: Vec<Scene> = (0..8).map(|n| slot(&ui, n)).collect();
    assert_eq!(after, before);
}

/// SAVE → 5 over a saved slot 5 asks; CANCEL and MENU leave it, SAVE OVER
/// writes it; B2 drops the prompt and opens ring 2. Over a neutral slot,
/// or the playing one, it saves at once.
#[test]
fn save_over_another_scene_asks() {
    let mut ui = in_orbit();
    to_scn(&mut ui);
    // Neutral: at once.
    edit_live(&mut ui, PitchClass::E);
    save_to(&mut ui, 5);
    assert!(!ui.prompt_open());
    assert_eq!(toast(&mut ui), "SCENE 5 SAVED");
    let five = slot(&ui, 4);
    assert_eq!(five, *ui.project().orbit().live());
    assert_ne!(five, Scene::neutral());

    edit_live(&mut ui, PitchClass::F);
    for cancel in [Menu, Seq] {
        save_to(&mut ui, 5);
        assert_eq!(question(&ui), "SAVE OVER SCENE 5?");
        tap(&mut ui, cancel);
        assert!(!ui.prompt_open());
        assert_eq!(slot(&ui, 4), five, "{cancel:?} leaves it");
    }
    // B2 drops it, and is a ring key.
    save_to(&mut ui, 5);
    assert!(ui.prompt_open());
    tap(&mut ui, B2);
    assert!(!ui.prompt_open());
    assert_eq!(ui.location().orbit().unwrap().ring().get(), 1);
    assert_eq!(slot(&ui, 4), five);
    to_scn(&mut ui);

    save_to(&mut ui, 5);
    feed(&mut ui, Input::turn(A, -9));
    tap(&mut ui, Edit); // SAVE OVER
    assert!(!ui.prompt_open());
    assert_eq!(slot(&ui, 4), *ui.project().orbit().live());
    assert_eq!(slot(&ui, 4).chords.tonic, PitchClass::F);
    assert_eq!(toast(&mut ui), "SCENE 5 SAVED");

    // Neutral slot 6: at once.
    save_to(&mut ui, 6);
    assert!(!ui.prompt_open());
    assert_eq!(slot(&ui, 5), *ui.project().orbit().live());
    // The playing slot: at once.
    edit_live(&mut ui, PitchClass::G);
    save_to(&mut ui, 1);
    assert!(!ui.prompt_open());
    assert_eq!(slot(&ui, 0).chords.tonic, PitchClass::G);
}

/// SAVE OVER on slot 5 refused when slot 5 was written while the prompt
/// was open: the slot keeps that write.
#[test]
fn a_changed_slot_refuses_the_prompt() {
    let mut ui = in_orbit();
    to_scn(&mut ui);
    edit_live(&mut ui, PitchClass::E);
    save_to(&mut ui, 5);
    let _ = ui.step_toast(0);
    edit_live(&mut ui, PitchClass::F);
    save_to(&mut ui, 5);
    assert!(ui.prompt_open());
    // Meanwhile slot 5 is written.
    edit_live(&mut ui, PitchClass::G);
    let c = Confirmed::<SceneSlot>::unasked(ui.project().orbit(), S[4]);
    ui.project_mut()
        .orbit_mut()
        .overwrite_scene(c)
        .expect("nothing queued");
    let meanwhile = slot(&ui, 4);
    edit_live(&mut ui, PitchClass::B);
    feed(&mut ui, Input::turn(A, -9));
    tap(&mut ui, Edit); // SAVE OVER
    assert!(!ui.prompt_open());
    assert_eq!(slot(&ui, 4), meanwhile, "refused");
    assert_eq!(toast(&mut ui), "SCENE CHANGED");
}

/// The header reads the playing scene, on CHRD and SCN, and redraws when a
/// switch lands: its region key holds the scene.
#[test]
fn the_header_reads_the_playing_scene() {
    let mut ui = in_orbit();
    to_scn(&mut ui);
    let header = |ui: &UiState| ui.drawn_key(RegionKind::Header);
    let mut fb = screen::Fb::new();
    let perf = chimera_core::ui::perf::PerfStats::zero();
    ui.render_dirty_with_scope(&mut fb, &perf, &screen::scope_fixture());
    let before = header(&ui);
    feed(&mut ui, Input::turn(A, 2));
    // Stopped: the runner adopts at once; its view lands it.
    let v = OrbitView {
        playing: S[2],
        cue: None,
        acked: ui.orbit().log().head(),
        ..OrbitView::default()
    };
    ui.set_orbit_view(&v);
    assert_eq!(ui.project().orbit().current(), S[2]);
    ui.render_dirty_with_scope(&mut fb, &perf, &screen::scope_fixture());
    let after = header(&ui);
    assert_ne!(after, before, "the header redraws");
    assert!(matches!(after, Some(RegionData::Header { names: 3, .. })));
}

/// SEQ saves nothing on any ORBIT page (ADR 0081): scene saving is SCN's
/// SAVE and SETTINGS › ORBIT's.
#[test]
fn seq_saves_nothing_on_any_orbit_page() {
    use chimera_core::orbit::chords::ScaleKind;
    let mut ui = in_orbit();
    ui.project_mut()
        .orbit_mut()
        .live_mut_for_test()
        .chords
        .scale = ScaleKind::Custom;
    // SCALE in focus on ORB, CUSTOM its top: EDIT there opens CUSTOM.
    feed(&mut ui, Input::turn(chimera_hal::EncoderId::C, 1));
    let mut seen = Vec::new();
    for _ in 0..4 {
        for _ in 0..3 {
            let at = ui.location();
            let saved = slot(&ui, 0).chords.tonic;
            edit_live(
                &mut ui,
                *PitchClass::ALL.iter().find(|&&t| t != saved).unwrap(),
            );
            tap(&mut ui, Seq);
            assert_ne!(slot(&ui, 0), *ui.project().orbit().live(), "not saved");
            assert!(matches!(ui.step_toast(0), ToastStep::Idle), "no toast");
            // SEQ is up a sub-page: back to where it was pressed.
            ui.go_for_test(at);
            seen.push(ui.page_def().id);
            // ORB's and RING's sub-pages; EDIT does nothing elsewhere.
            if ORBIT_SCN.id != ui.page_def().id {
                tap(&mut ui, Edit);
            }
        }
        feed(&mut ui, Input::press(Plus));
    }
    use chimera_core::ui::orbit::{
        ORBIT_CHRD, ORBIT_CUSTOM, ORBIT_NOTES, ORBIT_ORB, ORBIT_RHYTHM, ORBIT_VOICE,
    };
    for def in [
        &ORBIT_ORB,
        &ORBIT_RHYTHM,
        &ORBIT_VOICE,
        &ORBIT_NOTES,
        &ORBIT_CHRD,
        &ORBIT_CUSTOM,
        &ORBIT_SCN,
    ] {
        assert!(seen.contains(&def.id), "{}", def.short);
    }
}
