// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn b_turns_between_project_and_library_and_lists_once() {
    let mut r = Rig::new();
    assert_eq!(r.ui.lib_tab(), Tab::Project);
    r.open_library();
    let reads = r.reads();
    assert!(r.ui.card_pending(), "LIBRARY on screen lists");
    r.work();
    assert!(r.reads() > reads);
    r.turn(EncoderId::B, -1);
    assert_eq!(r.ui.lib_tab(), Tab::Project);
    r.turn(EncoderId::B, 1);
    assert!(!r.ui.card_pending(), "cached");
    let reads = r.reads();
    r.work();
    assert_eq!(r.reads(), reads);
}

#[test]
fn mix_edit_in_library_names_then_saves() {
    let mut r = Rig::new();
    r.open_library();
    r.work();
    r.feed(Input::chord(ButtonId::Mix, ButtonId::Edit));
    assert_eq!(r.ui.naming_title_for_test(), Some("SOUND NAME"));
    let status = r.ui.project_status();
    let part = r.ui.project().part(P1).sound.name;
    tap(&mut r.ui, ButtonId::Edit);
    r.work();
    assert_eq!(r.toast(), "SAVED TO LIBRARY");
    assert_eq!(r.sounds(), vec![1]);
    assert_eq!(r.ui.project_status(), status);
    assert_eq!(r.ui.project().part(P1).sound.name, part);
    assert!(r.ui.location().browse().is_some(), "back on the browser");
    assert_eq!(r.cursor_id(), Some(1));
}

#[test]
fn menu_cancels_library_naming_back_to_the_browser() {
    let mut r = Rig::new();
    r.open_library();
    r.work();
    r.feed(Input::chord(ButtonId::Mix, ButtonId::Edit));
    tap(&mut r.ui, ButtonId::Menu);
    assert!(r.ui.naming().is_none());
    assert!(r.ui.location().browse().is_some());
    assert!(!r.ui.card_pending());
    assert!(r.sounds().is_empty());
}

#[test]
fn save_to_library_row_in_settings_part() {
    open_door();
    let mut ui = UiState::new();
    screen::to_leaf(&mut ui, &["PART"]);
    for _ in 0..chimera_core::ui::settings::SAVE_TO_LIB_ROW {
        feed(&mut ui, Input::press(ButtonId::Plus));
    }
    feed(&mut ui, Input::press(ButtonId::Edit));
    assert_eq!(ui.naming_title_for_test(), Some("SOUND NAME"));
    let crumbs = ui.crumbs().unwrap().to_string();
    assert!(crumbs.ends_with("› SAVE TO LIB"), "{crumbs}");
}

#[test]
fn edit_loads_into_the_part_and_the_project_reads_modified() {
    let mut r = Rig::new();
    r.library_with(&factory_sound(0));
    r.open_library();
    r.work();
    let slot = r.ui.project().pool().first_free().unwrap();
    r.press(ButtonId::Edit);
    r.work();
    assert_eq!(r.toast(), format!("LOADED TO SLOT {}", slot.index() + 1));
    let engine = r.ui.project().part(P1).sound.engine();
    assert_eq!(r.ui.location(), Location::part_home(P1, engine));
    assert!(
        r.ui.project()
            .pool()
            .get(slot)
            .unwrap()
            .matches(&factory_sound(0))
    );
    let p = r.ui.project();
    assert_eq!(sound_status(p.part(P1), p.pool()), SoundStatus::Clean);
    assert_eq!(r.ui.project_status(), ProjectStatus::Modified);
}

#[test]
fn an_edited_part_asks_and_replace_loads() {
    let mut r = Rig::new();
    r.library_with(&factory_sound(0));
    r.edit_part();
    r.start_load();
    assert_eq!(r.ui.prompt_kind_for_test(), Some(AskKind::LoadLibrary));
    let (q, why) = r.ui.prompt_words_for_test().unwrap();
    assert_eq!(
        (q.as_str(), why.as_str()),
        ("LOAD INTO P1?", "P1 IS EDITED")
    );
    r.answer(LibraryAnswer::Replace);
    r.work();
    assert!(r.toast().starts_with("LOADED TO SLOT "));
}

#[test]
fn cancel_loads_nothing() {
    let mut r = Rig::new();
    r.library_with(&factory_sound(0));
    r.edit_part();
    r.start_load();
    let counts = r.counts();
    r.answer(LibraryAnswer::Cancel);
    assert!(!r.ui.card_pending());
    assert_eq!(r.counts(), counts);
}

#[test]
fn save_part_first_that_takes_the_room_refuses_and_keeps_the_save() {
    let mut r = Rig::new();
    r.library_with(&factory_sound(0));
    r.edit_part();
    let edited = r.ui.project().part(P1).sound.clone();
    let needs = Offer::of(r.ui.project(), P1).save_needs();
    set_free_to(r.ui.project_mut(), needs);
    r.start_load();
    r.answer(LibraryAnswer::SavePartFirst);
    r.work();
    let p = r.ui.project();
    assert_eq!(
        sound_status(p.part(P1), p.pool()),
        SoundStatus::Clean,
        "saved"
    );
    assert!(p.part(P1).sound.bits_eq(&edited), "not replaced");
    let why = r.ui.refusal().expect("POOL FULL in the band");
    assert!(why.starts_with("NEEDS "), "{why}");
}

#[test]
fn a_midi_edit_during_the_source_read_refuses() {
    let mut r = Rig::new();
    tape_library(&mut r, 100.0, "TAPE");
    r.start_load();
    r.one_pass(); // the read; the stream starts
    r.one_pass(); // a chunk
    assert!(r.ui.card_pending(), "still streaming");
    let counts = r.counts();
    // A MIDI CC on Part 1.
    r.ui.project_mut().edit_part(P1).sound.params.out.volume = 0.1;
    r.work();
    assert_eq!(r.toast(), "PART CHANGED");
    assert_eq!(r.counts(), counts, "no source, no slot");
}

/// A CC ramp on Part 1 through the source read (spec § 1): dropped while
/// the load is pending, so the adopt's witness holds.
#[cfg(feature = "midi-map")]
#[test]
fn a_cc_during_the_source_read_is_dropped() {
    use chimera_core::midi_in::{Cc, CcEvent};
    use chimera_hal::Ms;
    let mut r = Rig::new();
    tape_library(&mut r, 100.0, "TAPE");
    let ev = CcEvent {
        channel: r.ui.project().part(P1).mix.channel,
        cc: Cc::new(74).unwrap(),
        value: 0,
    };
    // INIT's CC 74 heard: CUTOFF ramps from the next pass.
    r.ui.hear_ccs(core::iter::once(ev), Ms(1_000), true);
    r.start_load();
    r.one_pass(); // the read; the stream starts
    assert!(r.ui.card_pending(), "still streaming");
    r.ui.hear_ccs(core::iter::once(ev), Ms(1_010), true);
    r.work();
    assert!(r.toast().starts_with("LOADED TO SLOT "));
}

/// A source lost while a load waits still says so (private #818): the notes
/// already let go, busy or not.
#[cfg(feature = "midi-map")]
#[test]
fn a_lost_source_during_a_load_toasts() {
    use chimera_core::midi_in::{CtrlEvent, Port};
    use chimera_hal::Ms;
    let mut r = Rig::new();
    tape_library(&mut r, 100.0, "TAPE");
    r.start_load();
    r.one_pass(); // the read; the stream starts
    assert!(r.ui.card_pending(), "still streaming");
    let lost = (Port::Din, CtrlEvent::SensingLost);
    r.ui.hear_ccs(core::iter::once(lost), Ms(1_000), true);
    assert_eq!(r.toast(), "DIN MIDI LOST");
}

/// A CC heard while SAVE TO LIBRARY waits (private #528): a save replaces
/// nothing the bindings point at, so CUTOFF moves.
#[cfg(feature = "midi-map")]
#[test]
fn a_cc_during_a_library_save_is_heard() {
    use chimera_core::midi_in::{Cc, CcEvent};
    use chimera_hal::Ms;
    let mut r = Rig::new();
    r.open_library();
    r.work();
    r.feed(Input::chord(ButtonId::Mix, ButtonId::Edit));
    tap(&mut r.ui, ButtonId::Edit);
    assert!(r.ui.card_pending(), "the save waits");
    let cutoff = r.ui.project().part(P1).sound.params.filter.cutoff;
    let ev = CcEvent {
        channel: r.ui.project().part(P1).mix.channel,
        cc: Cc::new(74).unwrap(),
        value: 0,
    };
    r.ui.hear_ccs(core::iter::once(ev), Ms(1_000), true);
    r.work();
    assert_eq!(r.toast(), "SAVED TO LIBRARY");
    r.ui.hear_ccs(core::iter::empty::<CcEvent>(), Ms(1_500), true);
    assert_ne!(r.ui.project().part(P1).sound.params.filter.cutoff, cutoff);
}
