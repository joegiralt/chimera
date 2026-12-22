// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// MODEL onto WALK writes its defaults for the DIRECTION it keeps: once
/// through FADE holds, around a loop 32 ms; TRON off. DIRECTION across
/// once and loop writes LENGTH and FADE (ADR 0203). The disk keeps WALK's
/// code and DIRECTION's in MODE.
#[test]
fn model_edit_writes_play_and_its_mode() {
    use chimera_core::block::DiskCode;
    use chimera_core::dsp::tape_engine::FADE_HOLD;
    use chimera_core::ui::part_page::{Edit, edit};
    let mut s = Sound::init(EngineType::Tape);
    assert_eq!(s.params.tape().way(), Way::Loop);
    let (model, dir) = (tape(P::MODEL), tape(P::MODE));
    assert!(edit(
        &mut s.params,
        dir,
        Edit::To(Direction::Forward as u8 as f32)
    ));
    let t = *s.params.tape();
    assert_eq!((t.way(), t.drag, t.size), (Way::One, FADE_HOLD, 1.0));
    assert_eq!(s.params.envelopes[0].sustain, 1.0, "ONE's hit");
    s.params.tape_mut().expect("a TAPE Sound").drag = 0.7;
    assert!(edit(
        &mut s.params,
        dir,
        Edit::To(Direction::Reverse as u8 as f32)
    ));
    assert_eq!(s.params.tape().drag, 0.7, "within once through, nothing");
    assert!(edit(
        &mut s.params,
        dir,
        Edit::To(Direction::Ping as u8 as f32)
    ));
    let t = *s.params.tape();
    assert_eq!((t.way(), t.drag, t.size), (Way::Ping, 0.3, 0.8));
    s.params.tape_mut().expect("a TAPE Sound").tron = Tron::On;
    assert!(edit(
        &mut s.params,
        model,
        Edit::To(TapeMachine::Scrub.index() as f32)
    ));
    let t = *s.params.tape();
    assert_eq!(
        t.enum_code(P::MODE),
        Some(Direction::Ping.disk_code()),
        "kept"
    );
    assert!(edit(&mut s.params, model, Edit::To(0.0)));
    let t = *s.params.tape();
    assert_eq!((t.way(), t.tron, t.drag), (Way::Ping, Tron::Off, 0.3));
    let mut one = Sound::init(EngineType::Tape);
    one.params
        .tape_mut()
        .expect("a TAPE Sound")
        .set_way(Way::One);
    assert_eq!(
        (
            one.params.tape().enum_code(P::MODEL),
            one.params.tape().enum_code(P::MODE)
        ),
        (Some(0), Some(Direction::Forward.disk_code())),
        "PLAY's code and FORWARD's"
    );
}

/// A streamed source says why a note on it won't play (slice 1 § 2.3), in
/// the focus band as every other refusal does: streams read forward only,
/// and the machines that seek need RAM.
#[test]
fn streamed_refusals_reach_the_band() {
    use chimera_core::stream::ring::{Rings, ThirdSlots};
    use chimera_core::stream::test_card::TestCard;
    use chimera_core::ui::source_cell::{PING_NEEDS_RAM, REVERSE_NEEDS_RAM};
    let text = |s: SourceState| {
        let (mut b, mut c) = (FmtBuf::new(), FmtBuf::new());
        s.text(&mut b);
        s.cell(&mut c);
        assert!(draw::text_width(&theme::FONT_VALUE, c.as_str(), 0) <= theme::CELL_COL_W - 4);
        format!("{} / {}", b.as_str(), c.as_str())
    };
    let whole = held_plain(&sine(24_000, 100.7, 720_000), 24_000);
    let rings: &'static Rings = Box::leak(Box::new(Rings::new()));
    let third: &'static ThirdSlots = Box::leak(Box::new(ThirdSlots::new()));
    let (_, card) = rings.sides(third).unwrap();
    let held = TestCard::new(card, &whole, 0).held(&[0, 0], 4_800);
    let r = SourceRef {
        crc: 0x5EED,
        frames: 720_000,
        rate: 24_000,
    };
    let mut ui = chimera_core::ui::UiState::new();
    ui.project_mut().source_store(r, &held).unwrap();
    let pool = ui.project().pool();
    let state = |model, mode, start, end| {
        let p = TapeEngineParams {
            machine: TapeMachine::of(model),
            direction: mode,
            start,
            end,
            ..TapeEngineParams::default()
        };
        text(SourceState::of(&p, Some(r), pool))
    };
    use Direction::{Forward as One, Loop, Ping, Reverse};
    // Streamed, the band gives its polyphony (private #698).
    let poly = "24K · 30.0 S · 7 STREAMS / 30.0 S";
    assert_eq!(state(TapeModel::Walk, Loop, 0.0, 1.0), poly);
    assert_eq!(state(TapeModel::Walk, One, 0.0, 1.0), poly);
    let ping = state(TapeModel::Walk, Ping, 0.0, 1.0);
    assert!(ping.starts_with(&format!("{PING_NEEDS_RAM} / ")), "{ping}");
    for mode in [One, Loop] {
        let rev = state(TapeModel::Walk, mode, 0.9, 0.1);
        assert!(rev.starts_with(&format!("{REVERSE_NEEDS_RAM} / ")), "{rev}");
    }
    for (m, why) in [
        (TapeModel::Scrub, "SCRUB NEEDS RAM"),
        (TapeModel::Stretch, "STRETCH NEEDS RAM"),
        (TapeModel::Transwave, "WAVE NEEDS RAM"),
    ] {
        let s = state(m, Loop, 0.0, 1.0);
        assert!(s.starts_with(&format!("{why} / ")), "{s}");
    }
    // REVERSE needs RAM; END before START plays it forward again.
    let rev = state(TapeModel::Walk, Reverse, 0.0, 1.0);
    assert!(rev.starts_with(&format!("{REVERSE_NEEDS_RAM} / ")), "{rev}");
    assert!(state(TapeModel::Walk, Reverse, 0.9, 0.1).starts_with("24K · "));
}

/// DIRECTION is WALK's: turned on SCRUB (a CC, a learn) it leaves SCRUB's
/// LENGTH and FADE be. On WALK with TRON on, once through writes TRON's
/// 32 ms, not HOLD (ADR 0203).
#[test]
fn direction_edit_writes_walks_defaults_only() {
    use chimera_core::dsp::tape_engine::FADE_HOLD;
    use chimera_core::ui::part_page::{Edit, edit};
    let dir = tape(P::MODE);
    let mut s = Sound::init(EngineType::Tape);
    s.params.tape_mut().expect("a TAPE Sound").machine = TapeMachine::Scrub;
    let (size, drag) = (s.params.tape().size, s.params.tape().drag);
    assert!(edit(
        &mut s.params,
        dir,
        Edit::To(Direction::Forward as u8 as f32)
    ));
    assert_eq!((s.params.tape().size, s.params.tape().drag), (size, drag));
    let mut w = Sound::init(EngineType::Tape);
    w.params.tape_mut().expect("a TAPE Sound").tron = Tron::On;
    assert!(edit(
        &mut w.params,
        dir,
        Edit::To(Direction::Forward as u8 as f32)
    ));
    assert!(w.params.tape().drag < FADE_HOLD, "{}", w.params.tape().drag);
}

/// The focus readout says MODEL and DIRECTION in full words where the
/// cell abbreviates them (review of private #761, m12): STRETCH, FORWARD; the
/// cell keeps STRCH and FWD. PING-PONG would push the glyph out: PING.
#[test]
fn readout_names_in_full() {
    use chimera_core::ui::fmt::fmt_val;
    let cell = |a, v| {
        let mut b = FmtBuf::new();
        fmt_val(&mut b, v, view::shown_fmt(a, &ctx_on(Way::Loop)).unwrap());
        b.as_str().to_owned()
    };
    let (model, dir) = (tape(P::MODEL), tape(P::MODE));
    assert_eq!(view::readout_word(model, 1.0 / 3.0, None), Some("STRETCH"));
    assert_eq!(cell(model, 1.0 / 3.0), "STRCH");
    assert_eq!(view::readout_word(dir, 0.0, None), Some("FORWARD"));
    assert_eq!(cell(dir, 0.0), "FWD");
    assert_eq!(view::readout_word(dir, 1.0, None), Some("PING"));
    // A held choice reads as itself: REVERSE held on a streamed source.
    assert_eq!(view::readout_word(dir, 0.0, Some(1)), Some("REVERSE"));
    assert_eq!(view::readout_word(tape(P::SIZE), 1.0, None), None);
    // Rendered: the cell abbreviates, the readout is the larger face.
    let mut ui = ui_at_deck();
    feed(&mut ui, Input::turn(EncoderId::A, 1)); // MODEL: WALK → STRETCH
    assert!(cell_reads(&render_ui(&ui), 0, "STRCH"));
}

/// private #709: a source WAVE can't play says what it needs in the band and what
/// to do in the hint's place, each inside the band.
#[test]
fn a_source_wave_cant_play_says_what_to_do() {
    use chimera_core::ui::draw::text_width;
    use chimera_core::ui::fmt::FmtBuf;
    use chimera_core::ui::theme::{CONTENT_W, FONT_LABEL, FONT_VALUE, LABEL_TRACKING};
    use chimera_core::ui::view::{SourceState, band_note};
    let mut band = FmtBuf::new();
    SourceState::NotWaveTable.text(&mut band);
    assert_eq!(band.as_str(), "NEEDS A WAVE TABLE");
    let w = text_width(&FONT_VALUE, band.as_str(), LABEL_TRACKING);
    assert!(w <= CONTENT_W, "band {w}px over {CONTENT_W}");
    let sound = chimera_core::preset::Sound::init(EngineType::Tape);
    let note = band_note(None, &sound, SourceState::NotWaveTable).expect("a hint");
    assert!(note.contains("TURN SOURCE"), "{note}");
    let w = text_width(&FONT_LABEL, note, LABEL_TRACKING);
    assert!(w <= CONTENT_W, "hint {w}px over {CONTENT_W}");
    assert_eq!(band_note(None, &sound, SourceState::None), None);
}
