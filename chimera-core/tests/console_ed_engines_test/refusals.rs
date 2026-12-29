// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Part 1 TAPE on a streamed 30 s 24 kHz source (tape_musical_ui_test's).
fn streamed() -> Fake {
    use chimera_core::storage::{SourceRef, TapeSource};
    use chimera_core::stream::ring::{Rings, ThirdSlots};
    use chimera_core::stream::test_card::TestCard;
    use common::tape::{held_plain, sine};
    let whole = held_plain(&sine(24_000, 100.7, 720_000), 24_000);
    let rings: &'static Rings = Box::leak(Box::new(Rings::new()));
    let third: &'static ThirdSlots = Box::leak(Box::new(ThirdSlots::new()));
    let (_, card) = rings.sides(third).unwrap();
    let bytes = TestCard::new(card, &whole, 0).held(&[0, 0], 4_800);
    let r = SourceRef {
        crc: 0x5EED,
        frames: 720_000,
        rate: 24_000,
    };
    let mut f = fake(EngineType::Tape);
    f.ui.project_mut().source_store(r, &bytes).unwrap();
    f.ui.project_mut().edit_part(P1).sound.source = Some(TapeSource { r, tune: None });
    let s = &f.ui.project().part(P1).sound;
    assert!(f.ui.project().pool().streamed(s.source_ref().unwrap()));
    f
}

#[test]
fn a_tape_turn_a_streamed_source_refuses_writes_nothing() {
    let mut f = streamed();
    // The review's repro: SCRUB on a streamed source.
    set(&mut f, "TAPE_ENG.MODEL", "#2");
    assert_eq!(get(&mut f, "TAPE_ENG.MODEL").1, "WALK");
    let (lines, _, _) = since(&mut f, 0);
    // Said only as the refusal: no value reads it.
    assert!(
        !lines
            .iter()
            .any(|l| l.starts_with("val ") && l.contains("NEEDS RAM")),
        "{lines:?}"
    );
    // Every MODEL and DIRECTION: lands where the box's turn lands, else
    // nothing written.
    let mut refused = 0;
    for a in [held::MODEL, held::DIRECTION] {
        for i in 0..4u8 {
            set(&mut f, "TAPE_ENG.MODEL", "#0");
            set(&mut f, &ed(a), "#0");
            let turn = TapeTurn::of(a, f32::from(i)).unwrap();
            let why = Pick::Tape(turn).why(&f.ui.project().part(P1).sound, Source::Streamed);
            set(&mut f, &ed(a), &format!("#{i}"));
            let want = if why.is_some() { 0.0 } else { f32::from(i) };
            assert_eq!(get(&mut f, &ed(a)).0, want, "{} #{i}: {why:?}", ed(a));
            refused += usize::from(why.is_some());
        }
    }
    assert!(refused >= 3, "{refused}");
}

#[test]
fn a_formant_kind_or_algorithm_past_the_budget_writes_nothing() {
    let mut f = fake(EngineType::Algo);
    let formant = OpKind::Formant.code();
    let mut refused = 0;
    for op in Op::ALL {
        let a = ParamAddr::new(
            BlockRef::AlgoOp(op),
            chimera_engine::dsp::algo::params::AlgoOpParams::WAVE,
        );
        let was = get(&mut f, &ed(a)).0;
        let why =
            Pick::Wave(op, OpKind::Formant).why(&f.ui.project().part(P1).sound, Source::InRam);
        set(&mut f, &ed(a), &format!("#{formant}"));
        let want = if why.is_some() {
            was
        } else {
            f32::from(formant)
        };
        assert_eq!(get(&mut f, &ed(a)).0, want, "{op:?}: {why:?}");
        refused += usize::from(why.is_some());
    }
    assert!(refused > 0, "the budget never refused a formant");
    for side in [AlgSide::A, AlgSide::B] {
        let a = ParamAddr::new(BlockRef::Algo, side.param());
        for code in 0..32u8 {
            let was = get(&mut f, &ed(a)).0;
            let why = Pick::Alg(side, AlgoId::clamped(code))
                .why(&f.ui.project().part(P1).sound, Source::InRam);
            set(&mut f, &ed(a), &format!("#{code}"));
            let want = if why.is_some() { was } else { f32::from(code) };
            assert_eq!(get(&mut f, &ed(a)).0, want, "{side:?} {code}: {why:?}");
        }
    }
}

#[test]
fn an_ed_set_on_a_held_cell_ends_the_hold() {
    use chimera_hal::EncoderId;
    let mut f = streamed_at_deck();
    let dir = ed(held::DIRECTION);
    // The box holds PING-PONG, refused, dimmed.
    screen::feed(&mut f.ui, screen::Input::turn(EncoderId::D, 1));
    assert!(f.ui.held_choice().is_some(), "PING-PONG held");
    // The editor's FORWARD lands, and the hold is gone.
    set(&mut f, &dir, "#0");
    assert!(f.ui.held_choice().is_none(), "a landed set ends the hold");
    // Held again; a refused set ends it too, and says why.
    screen::feed(&mut f.ui, screen::Input::turn(EncoderId::D, 3));
    assert!(f.ui.held_choice().is_some(), "held again");
    f.ui.step_toast(60_000);
    set(&mut f, &dir, "#3");
    assert!(f.ui.held_choice().is_none(), "a refused set ends the hold");
    assert_eq!(toast(&mut f).as_deref(), Some("PING NEEDS RAM · STREAMED"));
}

#[test]
fn a_refused_ed_set_says_why_as_a_cc_does() {
    // TAPE: the streamed source's reason.
    let mut f = streamed_at_deck();
    f.ui.step_toast(60_000);
    set(&mut f, "TAPE_ENG.MODEL", "#2");
    assert_eq!(toast(&mut f).as_deref(), Some("SCRUB NEEDS RAM · STREAMED"));
    // ALGO: the formant budget, as a CC past it says.
    let mut f = fake(EngineType::Algo);
    let formant = OpKind::Formant.code();
    let mut said = None;
    for op in Op::ALL {
        let a = ParamAddr::new(
            BlockRef::AlgoOp(op),
            chimera_engine::dsp::algo::params::AlgoOpParams::WAVE,
        );
        f.ui.step_toast(60_000);
        set(&mut f, &ed(a), &format!("#{formant}"));
        if let Some(t) = toast(&mut f) {
            said = Some(t);
        }
    }
    assert_eq!(said.as_deref(), Some("FORMANT BUDGET FULL"));
    // DRUM: a 9th group, its own words.
    let mut f = fake(EngineType::Drum);
    f.ui.step_toast(60_000);
    set(&mut f, "PAD3.CHOKE", "OFF");
    assert!(
        toast(&mut f).is_some_and(|t| t.contains("GROUPS")),
        "the groups' reason"
    );
    // A set that lands says nothing.
    f.ui.step_toast(60_000);
    set(&mut f, "PAD5.LEVEL", "40");
    assert_eq!(toast(&mut f), None);
}

/// A refused choice the box dims in its cell: `ed get` says it in a
/// `held` line after the stored value's, and `ed since` tells it as it
/// comes and goes, so the editor dims what the box dims (private #1002).
#[test]
fn a_dimmed_choice_is_said_as_held() {
    use chimera_hal::EncoderId;
    let mut fix = streamed_at_deck();
    let dir = ed(held::DIRECTION);
    let (_, cursor, _) = since(&mut fix, 0);
    let (_, stored_text) = get(&mut fix, &dir);
    // The box holds PING, refused, dimmed; LOOP stays stored.
    screen::feed(&mut fix.ui, screen::Input::turn(EncoderId::D, 3));
    assert!(fix.ui.held_choice().is_some(), "PING held");
    let got = ask(&mut fix, &format!("ed get {dir}\n"));
    let lines: Vec<&str> = got.lines().collect();
    assert_eq!(get(&mut fix, &dir).1, stored_text, "the stored choice");
    assert!(lines[0].starts_with(&format!("val {dir} ")), "{got}");
    assert_eq!(lines[1], format!("held {dir} 1 \"PING\""), "{got}");
    assert_eq!(lines[2], "OK");
    // Since: the hold is told, then its end.
    let (lines, cursor, _) = since(&mut fix, cursor);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with(&format!("held {dir} "))),
        "{lines:?}"
    );
    set(&mut fix, &dir, "#0");
    assert!(fix.ui.held_choice().is_none());
    let (lines, _, _) = since(&mut fix, cursor);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with(&format!("val {dir} "))),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|line| line.starts_with("held ")),
        "{lines:?}"
    );
}

/// A stored value moved under a hold (a CC, the other client's set) is
/// told while the hold still shows: its `val`, then the `held` again.
/// ALG B's A3 held past the formant budget; the stored ALG B moves.
#[test]
fn a_stored_change_under_a_hold_is_told() {
    use chimera_core::dsp::algo::algorithms::AlgoId;
    use chimera_core::dsp::algo::kinds::OpKind;
    use chimera_core::ui::nav::PartChain;
    use chimera_hal::EncoderId;
    use screen::{Input, feed};
    let mut fix = Fake::new();
    screen::load_init(&mut fix.ui, EngineType::Algo);
    let was = PartChain::of(&fix.ui.project().part(P1).sound);
    {
        let algo = fix
            .ui
            .project_mut()
            .edit_part(P1)
            .sound
            .params
            .algo_mut()
            .expect("an ALGO Sound");
        algo.try_set_algs(AlgoId::A1, AlgoId::A1).unwrap();
        for op in 0..3 {
            algo.try_set_kind(op, OpKind::Formant).unwrap();
        }
    }
    fix.ui.replaced_for_test(was);
    for by in [-1, 1, 1] {
        feed(&mut fix.ui, Input::turn(EncoderId::B, by));
    }
    assert!(fix.ui.held_choice().is_some(), "A3 held");
    let (_, cursor, _) = since(&mut fix, 0);
    let (_, cursor, _) = since(&mut fix, cursor);
    // As a CC writes it: the hold stays.
    let algo = fix
        .ui
        .project_mut()
        .edit_part(P1)
        .sound
        .params
        .algo_mut()
        .expect("an ALGO Sound");
    let other = (0..32)
        .filter_map(AlgoId::from_index)
        .filter(|&alg| alg != AlgoId::A1 && alg != AlgoId::A3)
        .find(|&alg| algo.try_set_algs(AlgoId::A1, alg).is_ok());
    assert!(other.is_some(), "another ALG B the budget takes");
    assert!(fix.ui.held_choice().is_some(), "still held");
    let (lines, _, _) = since(&mut fix, cursor);
    let at = lines
        .iter()
        .position(|line| line.starts_with("val ALGO.ALG_B "));
    assert!(at.is_some(), "{lines:?}");
    assert!(
        at.and_then(|line| lines.get(line + 1))
            .is_some_and(|next| next.starts_with("held ALGO.ALG_B ")),
        "{lines:?}"
    );
}
