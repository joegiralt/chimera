// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// `s` as an installed factory file's bytes, described by `note`.
fn described(s: &Sound, note: &str) -> Vec<u8> {
    let h = Header {
        kind: FileKind::Sound,
        generation: Generation::FIRST,
        name: Some(s.name),
    };
    let note = chimera_core::storage::Note::new(note).unwrap();
    let mut sink = VecSink(Vec::new());
    write_file(&mut sink, &h, &mut |w| {
        encode_library_sound(s, &ST, Some(&note), w)
    })
    .unwrap();
    sink.0
}

/// Review Focus 2: LIBRARY lists user ids only, FACTORY factory ids only,
/// both by parse; FACTORY lowest id first.
#[test]
fn tabs_partition_ids() {
    let mut r = Rig::new();
    let s = factory_sound(0);
    for id in [5, 9_150_000, 9_100_001] {
        r.put_raw(id, &stamped(&s));
    }
    r.open_library();
    r.work();
    assert_eq!(r.page(), (vec![5], false, false));
    r.turn(EncoderId::B, 1);
    assert_eq!(r.ui.lib_tab(), Tab::Factory);
    assert!(r.ui.card_pending(), "FACTORY lists again: one page static");
    r.work();
    assert_eq!(r.page(), (vec![9_100_001, 9_150_000], false, false));
    r.turn(EncoderId::B, -1);
    r.work();
    assert_eq!(r.page().0, vec![5]);
}

/// MIX + EDIT and MIX + MINUS do nothing in FACTORY: no NAMING, no
/// prompt, nothing written.
#[test]
fn factory_mix_edit_and_mix_minus_write_nothing() {
    let mut r = Rig::new();
    r.put_raw(
        9_100_001,
        &described(&factory_sound(0), "A DESCRIBED SOUND"),
    );
    r.open_factory();
    r.work();
    let writes = r.st.writes;
    r.feed(Input::chord(ButtonId::Mix, ButtonId::Edit));
    assert_eq!(r.ui.naming_title_for_test(), None);
    r.feed(Input::chord(ButtonId::Mix, ButtonId::Minus));
    assert!(!r.ui.prompt_open());
    r.work();
    assert_eq!(r.st.writes, writes);
    assert_eq!(r.sounds(), vec![9_100_001]);
}

/// EDIT in FACTORY is LIBRARY's load: the guard asks about an edited Part,
/// then `adopt`.
#[test]
fn factory_load_goes_through_guard_and_adopt() {
    let mut r = Rig::new();
    r.put_raw(
        9_100_001,
        &described(&factory_sound(2), "A DESCRIBED SOUND"),
    );
    r.edit_part();
    r.open_factory();
    r.work();
    r.press(ButtonId::Edit);
    assert_eq!(r.ui.prompt_kind_for_test(), Some(AskKind::LoadLibrary));
    r.answer(LibraryAnswer::Replace);
    let slot = r.ui.project().pool().first_free().unwrap();
    r.work();
    assert_eq!(r.toast(), format!("LOADED TO SLOT {}", slot.index() + 1));
    let p = r.ui.project();
    assert!(p.pool().get(slot).unwrap().matches(&factory_sound(2)));
    assert_eq!(sound_status(p.part(P1), p.pool()), SoundStatus::Clean);
}

/// 48 to a page, lowest id first: `NEXT ›` turns to the last 2, whose page
/// has `‹ PREVIOUS`.
#[test]
fn factory_pages_48() {
    let mut r = Rig::new();
    let bytes = stamped(&factory_sound(0));
    for i in 1..=50 {
        r.put_raw(9_100_000 + i, &bytes);
    }
    r.open_factory();
    r.work();
    let (ids, prev, next) = r.page();
    assert_eq!(
        (ids.len(), ids[0], ids[47], prev, next),
        (48, 9_100_001, 9_100_048, false, true)
    );
    r.turn(EncoderId::A, 48);
    assert_eq!(r.cursor_id(), None, "on NEXT ›");
    r.press(ButtonId::Edit);
    r.work();
    assert_eq!(r.page(), (vec![9_100_049, 9_100_050], true, false));
    assert_eq!(
        r.cursor_id(),
        Some(9_100_049),
        "lands on the page's first Sound"
    );
    r.turn(EncoderId::A, -2);
    r.press(ButtonId::Edit);
    r.work();
    let (ids, prev, next) = r.page();
    assert_eq!(
        (ids.len(), ids[0], prev, next),
        (48, 9_100_001, false, true)
    );
    assert_eq!(
        r.cursor_id(),
        Some(9_100_048),
        "lands on the page's last Sound"
    );
}

/// The title's three tabs in full and `· P8` fit `CONTENT_W`; with
/// `B ◂▸` they run past it, so the mark is on hint line 1.
#[test]
fn title_fits_content_w() {
    use chimera_core::ui::{browser, draw, theme};
    let part = draw::text_width(&theme::FONT_LABEL, "· P8", 0);
    let used = browser::title_tabs_end() - theme::MARGIN_X + browser::TITLE_GAP + part;
    assert!(
        used <= theme::CONTENT_W,
        "{used} px of {}",
        theme::CONTENT_W
    );
    let turn = draw::text_width(&theme::FONT_LABEL, browser::TURN, theme::LABEL_TRACKING);
    assert!(
        used + browser::TITLE_GAP + turn > theme::CONTENT_W,
        "B ◂▸ would fit the title"
    );
}

/// A byte outside 0x20-0x7E in a stored `Note` draws as `?`.
#[test]
fn note_unprintable_draws_question_mark() {
    let draw_with = |b: u8| {
        let mut r = Rig::new();
        let mut f = described(&factory_sound(0), "ABXC");
        let at = f.windows(4).position(|w| w == b"ABXC").unwrap();
        f[at + 2] = b;
        fix_crc(&mut f);
        r.put_raw(9_100_001, &f);
        r.open_factory();
        r.work();
        screen::render_ui(&r.ui).px
    };
    let unprintable = draw_with(0x01);
    assert!(unprintable == draw_with(b'?'), "0x01 draws as ?");
    assert!(unprintable != draw_with(b'X'), "the description is drawn");
}

/// The description is information: drawn with THEME's HINTS off too.
#[test]
fn factory_description_draws_with_hints_off() {
    use chimera_core::ui::theme_settings::ThemeSettings;
    let draw_with = |note: &str| {
        let mut r = Rig::new();
        r.put_raw(9_100_001, &described(&factory_sound(0), note));
        r.ui.set_theme(ThemeSettings {
            hints: false,
            ..ThemeSettings::DEFAULT
        });
        r.open_factory();
        r.work();
        screen::render_ui(&r.ui).px
    };
    assert!(draw_with("ONE DESCRIPTION") != draw_with("ANOTHER ONE"));
}

/// FACTORY keeps the selected row's description alone: a scroll queues its
/// peek (card work, under BUSY), nothing shows while it loads, then the
/// new row's description.
#[test]
fn factory_scroll_peeks_the_selected_description() {
    let mut r = Rig::new();
    r.put_raw(9_100_001, &described(&factory_sound(0), "ONE DESCRIPTION"));
    r.put_raw(9_100_002, &described(&factory_sound(1), "TWO DESCRIPTION"));
    r.open_factory();
    r.work();
    let note = |r: &Rig| r.ui.factory_note_for_test().map(|n| n.as_str().to_string());
    assert_eq!(note(&r).as_deref(), Some("ONE DESCRIPTION"));
    assert!(!r.ui.card_pending());
    r.turn(EncoderId::A, 1);
    assert_eq!(
        r.ui.library_cursor_id_for_test().map(|i| i.get()),
        Some(9_100_002)
    );
    assert!(r.ui.card_pending(), "the peek is card work");
    assert_eq!(note(&r), None, "nothing while it loads");
    let reads = r.st.reads;
    r.one_pass();
    assert!(r.st.reads > reads, "one file peeked");
    assert_eq!(note(&r).as_deref(), Some("TWO DESCRIPTION"));
    assert!(!r.ui.card_pending());
    // Back up: the slot is one, so the first row is peeked again.
    r.turn(EncoderId::A, -1);
    assert!(r.ui.card_pending());
    r.work();
    assert_eq!(note(&r).as_deref(), Some("ONE DESCRIPTION"));
}

/// A row whose page names no volume (so no file) fills the slot empty:
/// its peek ends, and BUSY with it.
#[test]
fn factory_row_with_no_file_fills_the_slot_empty() {
    let mut r = Rig::new();
    r.put_raw(9_100_001, &described(&factory_sound(0), "ONE DESCRIPTION"));
    r.put_raw(9_100_002, &described(&factory_sound(1), "TWO DESCRIPTION"));
    r.open_factory();
    r.work();
    r.ui.drop_library_volume_for_test();
    r.turn(EncoderId::A, 1);
    assert!(r.ui.card_pending());
    let reads = r.st.reads;
    r.one_pass();
    assert!(!r.ui.card_pending(), "no BUSY loop");
    assert_eq!(r.st.reads, reads, "nothing to read");
    assert_eq!(r.ui.factory_note_for_test(), None);
}

/// The selected file deleted between the listing and the scroll: its peek
/// is refused (gone), the page drops and lists again, and it settles: no
/// peek every pass.
#[test]
fn factory_peek_of_a_deleted_file_relists_once() {
    let mut r = Rig::new();
    r.put_raw(9_100_001, &described(&factory_sound(0), "ONE DESCRIPTION"));
    r.put_raw(9_100_002, &described(&factory_sound(1), "TWO DESCRIPTION"));
    r.open_factory();
    r.work();
    assert_eq!(r.page().0, vec![9_100_001, 9_100_002]);
    let v = r.st.inner.mount().unwrap();
    let gone = FileName::new(Dir::Sounds, b"S9100002", b"A").unwrap();
    r.st.inner.delete(v, gone).unwrap();
    r.turn(EncoderId::A, 1);
    r.one_pass();
    assert!(r.ui.library_page_for_test().is_none(), "the page dropped");
    r.work();
    assert_eq!(r.page().0, vec![9_100_001], "listed again");
    assert_eq!(
        r.ui.factory_note_for_test()
            .map(|n| n.as_str().to_string())
            .as_deref(),
        Some("ONE DESCRIPTION")
    );
    let reads = r.st.reads;
    for _ in 0..3 {
        r.one_pass();
    }
    assert_eq!(r.st.reads, reads, "settled: no peek every pass");
    assert!(!r.ui.card_pending());
}

/// Back from naming a LIBRARY save, the browser is still on LIBRARY.
#[test]
fn naming_returns_to_library() {
    let mut r = Rig::new();
    r.open_library();
    r.work();
    r.feed(Input::chord(ButtonId::Mix, ButtonId::Edit));
    tap(&mut r.ui, ButtonId::Edit);
    r.work();
    assert!(r.ui.location().browse().is_some());
    assert_eq!(r.ui.lib_tab(), Tab::Library);
}

#[test]
fn ed_part_during_a_library_load_is_swallowed_as_its_key_is() {
    let mut r = Rig::new();
    tape_library(&mut r, 100.0, "TAPE");
    r.start_load();
    r.one_pass();
    assert!(r.ui.card_pending(), "streaming");
    let at = r.ui.location();
    let mut q = chimera_core::console::EdState::new();
    q.follow(PartId::ALL[1]);
    open_door();
    chimera_core::bank2::ed_apply(&mut q, &mut r.ui);
    assert_eq!(r.ui.active_part, P1);
    assert_eq!(r.ui.location(), at);
}
