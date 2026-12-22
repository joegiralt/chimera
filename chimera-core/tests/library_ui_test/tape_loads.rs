// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn a_tape_load_streams_its_source_then_adopts() {
    let mut r = Rig::new();
    let sref = tape_library(&mut r, 100.0, "TAPE");
    r.start_load();
    let (srcs, snds) = r.counts();
    r.work();
    assert!(r.toast().starts_with("LOADED TO SLOT "));
    assert_eq!(r.counts(), (srcs + 1, snds + 1));
    let pool = r.ui.project().pool();
    assert!(pool.find_source(sref).is_some());
    assert_eq!(r.ui.project().part(P1).sound.source_ref(), Some(sref));
}

/// private #600: a TAPE library Sound whose source is too big for the arena loads
/// with it absent, then the SOURCE cell streams it as the heads the
/// Sound's own params place, as MIX + PLUS on SOURCE would.
#[test]
fn a_tape_load_too_big_whole_streams_its_source() {
    use chimera_core::dsp::tape_engine::Way;
    use chimera_core::stream::registry::StreamRegistry;
    chimera_core::bank2::DOOR_CELL.open_host_if_linked();
    let mut r = Rig::new();
    r.ui.project_mut()
        .set_streams(Box::leak(Box::new(StreamRegistry::new())));
    // 150,000 frames at 24 kHz: 225 KB, past the arena's 160 KB.
    let frames = 150_000;
    let data = held_plain(&sine(24_000, 100.0, frames), 24_000)[DESC_LEN..].to_vec();
    let h = SourceHead {
        sref: SourceRef {
            crc: source_crc(WholeShape::Plain, 1, &data),
            frames,
            rate: 24_000,
        },
        shape: Shape::Plain,
        count: 1,
        root: 6_000,
        period_q16: 0,
        name: SoundName::new("BIG").unwrap(),
    };
    Card::new()
        .run(&mut r.st.inner, |s, rd| write_source(s, rd, &h, &data))
        .unwrap()
        .result
        .unwrap();
    let mut s = Sound::init(EngineType::Tape);
    s.pick_source(&h, None);
    s.params.tape_mut().expect("a TAPE Sound").set_way(Way::One);
    s.name = SoundName::new("BIG").unwrap();
    r.library_with(&s);
    r.start_load();
    // M7: landed absent, SOURCE reads SOURCE MISSING, BUSY over it while
    // the head and heads load.
    r.one_pass();
    let mut band = chimera_core::ui::fmt::FmtBuf::new();
    r.ui.source_state().text(&mut band);
    assert_eq!(band.as_str(), "SOURCE MISSING");
    assert!(r.ui.src_busy_for_test(), "BUSY while it loads");
    r.work();
    assert!(r.toast().starts_with("LOADED TO SLOT "), "{}", r.toast());
    assert_eq!(r.ui.project().part(P1).sound.source_ref(), Some(h.sref));
    assert!(
        r.ui.project().pool().streamed(h.sref),
        "streamed as its heads"
    );
}

#[test]
fn a_source_not_on_the_card_loads_absent_and_says_so() {
    let mut r = Rig::new();
    let (h, _) = source(100.0);
    let mut s = Sound::init(EngineType::Tape);
    s.pick_source(&h, None);
    r.library_with(&s);
    r.start_load();
    r.work();
    assert_eq!(r.toast(), "SOURCE MISSING");
    assert_eq!(r.ui.project().part(P1).sound.source_ref(), Some(h.sref));
}

#[test]
fn a_pending_load_blocks_every_other_card_start() {
    let mut r = Rig::new();
    let first = tape_library(&mut r, 100.0, "ONE");
    tape_library(&mut r, 50.0, "TWO");
    r.open_library();
    r.work();
    // Newest first: TWO, then ONE.
    r.turn(EncoderId::A, 1);
    r.press(ButtonId::Edit);
    r.one_pass();
    assert!(r.ui.card_pending(), "streaming");
    // A second EDIT on the other row, LOAD PROJECT's listing, a SOURCE
    // card row: none queues.
    r.turn(EncoderId::A, -1);
    r.press(ButtonId::Edit);
    assert_eq!(r.toast(), "CARD BUSY", "the second load is refused aloud");
    // MIX + EDIT's save and MIX + PLUS's load, and nothing for a turn.
    for with in [ButtonId::Edit, ButtonId::Plus] {
        r.turn(EncoderId::A, 1);
        assert_eq!(r.ui.step_toast(0), ToastStep::Ended, "a turn asks nothing");
        r.feed(Input::held(ButtonId::Mix));
        r.feed(Input::chord(ButtonId::Mix, with));
        assert_eq!(r.toast(), "CARD BUSY", "{with:?}");
    }
    r.ui.queue_load_list_for_test();
    r.ui.start_source_list_for_test(P1);
    assert!(!r.ui.job_queued_for_test());
    r.work();
    // A SOURCE job would have taken the slot the stream is in, failing it.
    assert!(r.toast().starts_with("LOADED TO SLOT "));
    assert_eq!(r.ui.project().part(P1).sound.source_ref(), Some(first));
}

#[test]
fn a_source_load_blocks_a_library_load() {
    let mut r = Rig::new();
    r.library_with(&factory_sound(0));
    r.open_library();
    r.work();
    r.ui.start_source_list_for_test(P1);
    assert!(r.ui.src_busy_for_test());
    r.ui.library_edit_for_test();
    assert!(!r.ui.job_queued_for_test(), "refused while SOURCE works");
    assert_eq!(r.toast(), "CARD BUSY");
}

#[test]
fn menu_during_the_source_read_cancels() {
    let mut r = Rig::new();
    tape_library(&mut r, 100.0, "TAPE");
    r.start_load();
    r.one_pass();
    assert!(r.ui.card_pending());
    let counts = r.counts();
    tap(&mut r.ui, ButtonId::Menu);
    assert_eq!(r.toast(), "CANCELLED");
    assert!(!r.ui.in_settings(), "MENU's tap only cancels");
    r.work();
    assert_eq!(r.counts(), counts);
}

#[test]
fn skipped_params_say_so() {
    let mut r = Rig::new();
    r.put_raw(1, &skip_file());
    r.start_load();
    r.work();
    assert_eq!(r.toast(), "LOADED · SOME PARAMS SKIPPED");
}

#[test]
fn a_file_gone_since_listed_refuses_and_relists() {
    let mut r = Rig::new();
    let id = r.library_with(&factory_sound(0));
    r.open_library();
    r.work();
    let v = r.st.inner.mount().unwrap();
    let f = FileName::new(Dir::Sounds, &id.stem(), b"A").unwrap();
    r.st.inner.delete(v, f).unwrap();
    let counts = r.counts();
    r.press(ButtonId::Edit);
    r.work();
    assert_eq!(r.toast(), "FILE IS GONE");
    assert_eq!(r.counts(), counts);
    assert_eq!(r.cursor_id(), None, "re-listed: empty");
}

#[test]
fn mix_minus_acts_in_project_only() {
    let mut r = Rig::new();
    let p = r.ui.project();
    let unused = chimera_core::project::SlotId::ALL
        .into_iter()
        .find(|&s| p.pool().get(s).is_some() && p.users(s).is_empty())
        .unwrap();
    r.feed(Input::chord(ButtonId::Edit, ButtonId::B1));
    r.turn(EncoderId::A, unused.index() as i8);
    r.turn(EncoderId::B, 1);
    r.work();
    r.feed(Input::chord(ButtonId::Mix, ButtonId::Minus));
    assert!(!r.ui.prompt_open(), "LIBRARY: nothing");
    r.turn(EncoderId::B, -1);
    r.feed(Input::chord(ButtonId::Mix, ButtonId::Minus));
    assert_eq!(r.ui.prompt_kind_for_test(), Some(AskKind::ClearSlot));
}

#[test]
fn a_forgotten_page_relists_on_the_next_pass() {
    let mut r = Rig::new();
    r.open_library();
    r.work();
    r.ui.forget_library();
    let reads = r.reads();
    r.work();
    assert!(r.reads() > reads);
}

#[test]
fn a_lowest_free_save_lands_on_its_page() {
    let mut r = Rig::new();
    let s = factory_sound(1);
    r.put_raw(1, &stamped(&s));
    r.put_raw(LibId::USER_MAX, &stamped(&s));
    r.open_library();
    r.work();
    r.feed(Input::chord(ButtonId::Mix, ButtonId::Edit));
    tap(&mut r.ui, ButtonId::Edit);
    r.work();
    assert_eq!(r.toast(), "SAVED TO LIBRARY");
    assert_eq!(r.cursor_id(), Some(2));
}

#[test]
fn a_failed_listing_says_why_and_relists_on_the_next_entry() {
    let mut r = Rig::new();
    r.library_with(&factory_sound(0));
    r.st.inner.eject();
    r.open_library();
    r.work();
    assert_eq!(r.ui.library_err_for_test(), Some("NO CARD"));
    assert!(!r.ui.card_pending(), "not retried every pass");
    r.st.inner.insert();
    r.turn(EncoderId::B, -1);
    r.turn(EncoderId::B, 1);
    let reads = r.reads();
    r.work();
    assert!(r.reads() > reads);
    assert_eq!(r.ui.library_err_for_test(), None);
    assert_eq!(r.cursor_id(), Some(1));
}

#[test]
fn a_source_gone_before_its_stream_loads_absent() {
    let mut r = Rig::new();
    let sref = tape_library(&mut r, 100.0, "TAPE");
    r.open_library();
    r.work();
    // The read's TAPES listing sees it; the stream's doesn't.
    r.st.tapes = 0;
    r.st.hide_tapes = 1;
    r.press(ButtonId::Edit);
    r.work();
    assert_eq!(r.toast(), "SOURCE MISSING");
    let p = r.ui.project();
    assert_eq!(p.part(P1).sound.source_ref(), Some(sref));
    let id = p.pool().find_source(sref).unwrap();
    assert!(p.pool().source(id).unwrap().absent());
}

#[test]
fn save_part_first_asks_about_stale_parts_after_the_load() {
    use chimera_core::project::{PartFrom, PartSource, ReplaceGuard};
    let mut r = Rig::new();
    tape_library(&mut r, 100.0, "TAPE");
    // P2 plays P1's slot: a save over it leaves P2 Stale.
    let slot = r.ui.project().pool().first_free().unwrap();
    let t = r.ui.template();
    let p = r.ui.project_mut();
    p.pool_store(slot, &factory_sound(3)).unwrap();
    for part in [P1, PartId::ALL[1]] {
        let src = PartSource {
            part,
            from: PartFrom::Slot(slot),
        };
        let c = ReplaceGuard::check(p, t, src).unwrap();
        p.replace_part(c).unwrap();
    }
    r.edit_part();
    r.start_load();
    r.answer(LibraryAnswer::SavePartFirst);
    r.one_pass(); // the read; the stream starts
    assert!(r.ui.card_pending(), "streaming");
    assert!(!r.ui.prompt_open(), "not under the stream");
    r.work();
    assert!(r.toast().starts_with("LOADED TO SLOT "));
    let engine = r.ui.project().part(P1).sound.engine();
    assert_eq!(r.ui.location(), Location::part_home(P1, engine));
    assert_eq!(r.ui.prompt_kind_for_test(), Some(AskKind::UpdateStale));
}

#[test]
fn a_save_from_settings_drops_the_page_and_lists_on_entry() {
    let mut r = Rig::new();
    r.open_library();
    r.work();
    screen::to_leaf(&mut r.ui, &["PART"]);
    for _ in 0..chimera_core::ui::settings::SAVE_TO_LIB_ROW {
        r.press(ButtonId::Plus);
    }
    r.press(ButtonId::Edit);
    tap(&mut r.ui, ButtonId::Edit);
    r.one_pass();
    assert_eq!(r.toast(), "SAVED TO LIBRARY");
    assert!(!r.ui.card_pending(), "no page listed off the browser");
    while r.ui.in_settings() {
        tap(&mut r.ui, ButtonId::Menu);
    }
    r.feed(Input::chord(ButtonId::Edit, ButtonId::B1));
    assert!(r.ui.card_pending());
    r.work();
    assert_eq!(r.cursor_id(), Some(1));
}

#[test]
fn a_listing_that_fails_partway_keeps_its_rows_and_says_why() {
    use chimera_core::ui::browser::INFO_Y;
    let mut r = Rig::new();
    for i in 0..3 {
        r.library_with(&factory_sound(i));
    }
    // The directory pass, one peek, then the card fails.
    r.st.fail_after = r.reads() + 2;
    r.open_library();
    r.work();
    let msg = r.ui.library_err_for_test().expect("the failure is kept");
    let fb = screen::render_ui(&r.ui);
    let warn = |y0: i32, y1: i32| {
        (y0..y1).any(|y| (12..228).any(|x| fb.at(x, y) == chimera_core::ui::theme::WARN))
    };
    assert!(warn(INFO_Y - 9, INFO_Y + 1), "{msg} in WARN at INFO_Y");
    assert!(r.cursor_id().is_some(), "the rows that were read stay");
    let row0 = chimera_core::ui::browser::row_y(0);
    assert!(
        (row0 - 12..row0 + 2)
            .any(|y| (12..228).any(|x| fb.at(x, y) == chimera_core::ui::theme::BG)),
        "row 0 drawn on its pill"
    );
}
