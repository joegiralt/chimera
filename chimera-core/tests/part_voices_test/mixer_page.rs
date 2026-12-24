// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use chimera_core::dsp::algo::engine::FormantView;

/// MIX + B`p`, back to PRT, EDIT down to VOICES; RESERVE touched.
fn voices_page(b: ButtonId, setup: impl FnOnce(&mut Project)) -> UiState {
    let mut ui = screen::stack_ui();
    setup(ui.project_mut());
    feed(&mut ui, Input::chord(ButtonId::Mix, b));
    feed(&mut ui, Input::press(ButtonId::Minus));
    assert_eq!(ui.page_def().id, reg::PART.id);
    feed(&mut ui, Input::press(ButtonId::Edit));
    assert_eq!(ui.page_def().id, reg::PART_VOICES.id);
    ui.step_toast(60_000);
    ui
}

fn limit(m: u8, r: u8) -> Asked {
    Asked {
        max: MaxVoices::from_code(m).unwrap(),
        reserve: reserve(r),
    }
}

fn fits_band(s: &str) {
    let w = draw::text_width(&theme::FONT_LABEL, s, 0);
    assert!(w <= theme::CONTENT_W, "{s}: {w} px");
}

#[test]
fn the_labels_fit_their_cells() {
    for id in [PartParams::MAX_VOICES, PartParams::RESERVE] {
        let s = chimera_core::part::PART_SPECS
            .iter()
            .find(|s| s.id == id)
            .unwrap();
        let w = draw::text_width(&theme::FONT_LABEL, s.label, theme::LABEL_TRACKING);
        assert!(w <= theme::CELL_BAR_W, "{} is {w} px", s.label);
    }
    assert_eq!(
        reg::PART_VOICES.params.map(|s| s.binding).first().copied(),
        reg::PART.params.map(|s| s.binding).get(1).copied(),
        "MODE beside them"
    );
}

#[test]
fn the_rule_refuses_a_reserve_over_its_cap_and_reserves_past_the_pool() {
    let p = part(0);
    let s = Shares::from_parts(&asks(&[]));
    assert_eq!(s.refusal(p, limit(2, 2)), None);
    assert!(matches!(
        s.refusal(p, limit(2, 3)),
        Some(Refusal::OverCap(o)) if o.reserve() == reserve(3) && o.cap() == VoiceCap::new(2).unwrap()
    ));
    let s = Shares::from_parts(&asks(&[(1, limit(0, 8))]));
    assert_eq!(s.refusal(p, limit(0, 4)), None, "12 fits");
    assert!(matches!(
        s.refusal(p, limit(0, 5)),
        Some(Refusal::Overbooked(b)) if b.sum().get() == 13
    ));
    // Past the rule already (a file): coming down lands, going up doesn't.
    let s = Shares::from_parts(&asks(&[(1, limit(0, 8)), (0, limit(0, 7))]));
    assert!(matches!(s, Shares::Over(_)));
    assert_eq!(s.refusal(p, limit(0, 4)), None);
    assert!(s.refusal(p, limit(0, 8)).is_some());
    let s = Shares::from_parts(&asks(&[(0, limit(1, 4))]));
    assert_eq!(s.refusal(p, limit(2, 4)), None, "cap up, the excess down");
    assert!(s.refusal(p, limit(1, 5)).is_some(), "the excess up");
}

/// Part 2 reserves 10; Part 1's RESERVE turned to 3 would book 13: held
/// dimmed with its reason, nothing written; back to 2 it lands.
#[test]
fn a_reserve_past_the_pool_is_held_with_its_reason() {
    let mut ui = voices_page(ButtonId::B1, |p| {
        p.edit_part(part(1)).mix.set_voices(limit(0, 10))
    });
    feed(&mut ui, Input::turn(EncoderId::C, 2));
    assert_eq!(ui.project().part(part(0)).mix.voices(), limit(0, 2));
    assert!(ui.held_choice().is_none());
    feed(&mut ui, Input::turn(EncoderId::C, 1));
    assert_eq!(
        ui.project().part(part(0)).mix.voices(),
        limit(0, 2),
        "nothing written"
    );
    let shown = ui.held_choice().expect("3 held");
    assert_eq!(shown.held.code(), 3);
    assert!(matches!(shown.why, Reason::Voices(Refusal::Overbooked(b)) if b.sum().get() == 13));
    let why = held::reason(shown.why);
    assert_eq!(why.as_str(), "RESERVES 13 · POOL HOLDS 12");
    fits_band(why.as_str());
    let shot = screen::render_ui(&ui);
    assert!(screen::cell_reads(&shot, 2, "3"), "the held 3 shows");
    feed(&mut ui, Input::turn(EncoderId::C, -1));
    assert!(ui.held_choice().is_none());
    assert_eq!(ui.project().part(part(0)).mix.voices(), limit(0, 2));
}

/// MAX VOICES 2, then RESERVE 3: held; MAX VOICES down under a RESERVE
/// of 2 is held too.
#[test]
fn a_reserve_over_its_cap_is_held_either_way() {
    let mut ui = voices_page(ButtonId::B1, |_| {});
    feed(&mut ui, Input::turn(EncoderId::B, 2));
    feed(&mut ui, Input::turn(EncoderId::C, 2));
    assert_eq!(ui.project().part(part(0)).mix.voices(), limit(2, 2));
    feed(&mut ui, Input::turn(EncoderId::C, 1));
    let shown = ui.held_choice().expect("RESERVE 3 held");
    let why = held::reason(shown.why);
    assert_eq!(why.as_str(), "RESERVE 3 · VOICES 2");
    fits_band(why.as_str());
    feed(&mut ui, Input::turn(EncoderId::B, -1));
    let shown = ui.held_choice().expect("MAX VOICES 1 held");
    assert_eq!(shown.held.code(), 1);
    assert_eq!(held::reason(shown.why).as_str(), "RESERVE 2 · VOICES 1");
    assert_eq!(ui.project().part(part(0)).mix.voices(), limit(2, 2));
    // AUTO is below 1 in the list but caps nothing: it lands.
    feed(&mut ui, Input::turn(EncoderId::B, -1));
    assert_eq!(ui.project().part(part(0)).mix.voices(), limit(0, 2));
}

/// A set no turn held: refused aloud, nothing written.
#[test]
fn a_set_past_the_pool_is_refused_aloud() {
    let mut ui = voices_page(ButtonId::B1, |p| {
        p.edit_part(part(1)).mix.set_voices(limit(0, 12))
    });
    assert!(!ui.edit_to(part(0), held::RESERVE, 1.0));
    assert_eq!(ui.project().part(part(0)).mix.voices(), Asked::AUTO);
    match ui.step_toast(0) {
        ToastStep::Show(l) => assert_eq!(l.as_str(), "RESERVES 13 · POOL HOLDS 12"),
        s => panic!("no toast: {s:?}"),
    }
    assert!(ui.edit_to(part(0), held::MAX_VOICES, 4.0));
    assert_eq!(ui.project().part(part(0)).mix.voices().max, cap(4));
}

#[test]
fn the_reserve_cell_shows_the_reserves_booked() {
    let ui = voices_page(ButtonId::B1, |p| {
        p.edit_part(part(3)).mix.set_voices(limit(0, 3))
    });
    let parts = ui.project().perf().parts();
    let note = view::voices_note(held::RESERVE, parts, part(0), &FormantView::NONE, None).unwrap();
    assert_eq!(note.as_str(), "RESERVES 3/12");
    assert!(
        view::voices_note(held::MAX_VOICES, parts, part(0), &FormantView::NONE, None).is_none()
    );
}

/// A TAPE Part's MAX VOICES says its streams hold at eight, the rings'
/// (ADR 0341), whatever the cap; other engines say nothing.
#[test]
fn a_tape_parts_max_voices_says_streamed_notes_max_8() {
    use chimera_core::params::{EngineType, ParamSnapshot};
    use chimera_core::storage::{SourceRef, TapeSource};
    let ui = voices_page(ButtonId::B1, |p| {
        let e = p.edit_part(part(1));
        e.sound.params = ParamSnapshot::for_engine(EngineType::Tape);
        e.sound.source = Some(TapeSource {
            r: SourceRef {
                crc: 1,
                frames: 100,
                rate: 24_000,
            },
            tune: None,
        });
        e.mix.set_voices(limit(10, 0));
    });
    let parts = ui.project().perf().parts();
    let note = |p| view::voices_note(held::MAX_VOICES, parts, part(p), &FormantView::NONE, None);
    assert_eq!(note(1).unwrap().as_str(), "STREAMED NOTES MAX 8");
    assert!(note(0).is_none(), "not TAPE");
    // Capped at 8, nothing to say.
    let ui = voices_page(ButtonId::B1, |p| {
        let e = p.edit_part(part(1));
        e.sound.params = ParamSnapshot::for_engine(EngineType::Tape);
        e.mix.set_voices(limit(8, 0));
    });
    let parts = ui.project().perf().parts();
    assert!(
        view::voices_note(held::MAX_VOICES, parts, part(1), &FormantView::NONE, None).is_none()
    );
}

/// Under STACK: EDIT from PRT is VOICES, SEQ back up; EDIT on from
/// VOICES is EQ, then the Sound rung (ADR 0284).
#[test]
fn voices_sits_between_prt_and_the_sound_rung() {
    let mut ui = voices_page(ButtonId::B2, |_| {});
    screen::tap(&mut ui, ButtonId::Seq);
    assert_eq!(ui.page_def().id, reg::PART.id);
    feed(&mut ui, Input::press(ButtonId::Edit));
    feed(&mut ui, Input::press(ButtonId::Plus));
    assert_eq!(ui.page_def().id, reg::SENDS.id);
    feed(&mut ui, Input::press(ButtonId::Minus));
    assert_eq!(ui.page_def().id, reg::PART.id);
    feed(&mut ui, Input::press(ButtonId::Edit));
    feed(&mut ui, Input::press(ButtonId::Edit));
    // EQ under VOICES (ADR 0284), then the Sound rung.
    assert_eq!(ui.page_def().id, reg::PART_EQ.id);
    feed(&mut ui, Input::press(ButtonId::Edit));
    assert!(ui.location().browse().is_some(), "the Sound rung");
}

/// MODE, MAX VOICES and RESERVE share one `u16` (338 combinations, ADR
/// 0341), every combination round trips, and the Part block holds them
/// without growing (ADR 0281); 20 B with the EQ's byte (ADR 0284), once
/// the snapshots left AXI (ADR 0286).
#[test]
fn voicing_packs_mode_cap_and_reserve() {
    use chimera_core::part::{PartMode, Voicing};
    for mode in [PartMode::Mono, PartMode::Poly] {
        for m in 0..VoiceCount::VALUES {
            for r in 0..VoiceCount::VALUES {
                let l = Asked {
                    max: MaxVoices::from_code(m).unwrap(),
                    reserve: Reserve::from_code(r).unwrap(),
                };
                let v = Voicing::new(mode, l);
                assert_eq!((v.mode(), v.asked()), (mode, l));
            }
        }
    }
    assert_eq!(core::mem::size_of::<Voicing>(), 2);
    assert_eq!(core::mem::size_of::<PartParams>(), 20);
}

/// A held RESERVE stays held through a CC on any Part (here Part 3's
/// LEVEL and Part 1's own PAN): what it was judged against is unchanged.
/// Another Part's RESERVE moving drops it.
#[test]
fn a_held_value_stays_through_other_edits_and_drops_on_a_rule_change() {
    use chimera_core::part::PartParams as P;
    let mut ui = voices_page(ButtonId::B1, |p| {
        p.edit_part(part(1)).mix.set_voices(limit(0, 10))
    });
    feed(&mut ui, Input::turn(EncoderId::C, 3));
    assert!(ui.held_choice().is_some(), "3 held");
    let lvl = chimera_core::addr::ParamAddr::new(BlockRef::Part, P::LEVEL);
    let pan = chimera_core::addr::ParamAddr::new(BlockRef::Part, P::PAN);
    assert!(ui.edit_to(part(2), lvl, 0.5));
    assert!(ui.edit_to(part(0), pan, 0.25));
    assert!(ui.held_choice().is_some(), "still held after other edits");
    assert!(ui.edit_to(part(1), held::RESERVE, 4.0));
    assert!(
        ui.held_choice().is_none(),
        "Part 2's RESERVE moved: dropped"
    );
}

/// A slot's freeing rule and its reserve rule, side by side on `Strike`:
/// a held note keeps its slot and reserves; a released one frees and
/// doesn't; a DRUM hit frees with its voice and reserves until then.
#[test]
fn a_strike_says_when_its_slot_frees_and_whether_it_reserves() {
    use chimera_core::voice_alloc::{Key, Strike};
    let table = [
        (Strike::Note(Key::Down), false, true),
        (Strike::Note(Key::Up), true, false),
        (Strike::Hit(Key::Down), true, true),
        (Strike::Hit(Key::Up), true, true),
    ];
    for (s, frees, reserves) in table {
        assert_eq!(
            (s.ends_with_voice(), s.reserves()),
            (frees, reserves),
            "{s:?}"
        );
    }
}

#[test]
fn the_cells_steps_saturate_and_end() {
    use chimera_core::voice_limit::Edge;
    assert_eq!(MaxVoices::Auto.stepped(-1), MaxVoices::Auto);
    assert_eq!(MaxVoices::Auto.stepped(1), cap(1));
    assert_eq!(cap(11).stepped(5), cap(12));
    assert_eq!(MaxVoices::ended(Edge::High), cap(12));
    assert_eq!(MaxVoices::ended(Edge::Low), MaxVoices::Auto);
    assert_eq!(reserve(1).stepped(-3), Reserve::NONE);
    assert_eq!(Reserve::ended(Edge::High), reserve(12));
    assert_eq!(MaxVoices::from_f32(f32::NAN), MaxVoices::Auto);
    assert_eq!(MaxVoices::from_f32(-2.0), MaxVoices::Auto);
    assert_eq!(MaxVoices::from_f32(3.9), cap(3));
    assert_eq!(MaxVoices::from_f32(300.0), cap(12));
    assert_eq!(Reserve::from_f32(13.0), reserve(12));
}

/// The cells' names are their types' codes: `names[code]` is the code's
/// value as the cell shows it.
#[test]
fn the_cells_names_follow_their_codes() {
    use chimera_core::part::{MAX_VOICES_NAMES, RESERVE_NAMES};
    for code in 0..VoiceCount::VALUES {
        let max = MaxVoices::from_code(code).unwrap();
        let want = match max {
            MaxVoices::Auto => "AUTO".to_string(),
            MaxVoices::Cap(cap) => cap.count().get().to_string(),
        };
        assert_eq!(MAX_VOICES_NAMES[usize::from(code)], want);
        let reserve = Reserve::from_code(code).unwrap();
        assert_eq!(
            RESERVE_NAMES[usize::from(code)],
            reserve.count().get().to_string()
        );
    }
    assert_eq!(MAX_VOICES_NAMES.len(), usize::from(VoiceCount::VALUES));
}
