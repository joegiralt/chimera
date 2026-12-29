// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Operator A at FRMT and every other at NOISE: the budget is full, so
/// A's WAVE up from FRMT is refused, and stays (a turn shows it dimmed).
fn budget_full() -> Sound {
    let mut s = Sound::plain_init(EngineType::Algo);
    s.params
        .algo_mut()
        .expect("an ALGO Sound")
        .try_set_kind(0, OpKind::Formant)
        .unwrap();
    for i in 1..OPS {
        s.params
            .algo_mut()
            .expect("an ALGO Sound")
            .try_set_kind(i, OpKind::Noise)
            .unwrap();
    }
    s
}

#[test]
fn stepped_cc_past_the_formant_budget_is_refused_as_a_turn() {
    let full = ToastStep::Show(Line::new("FORMANT BUDGET FULL"));
    let kind = |b: &Bench| b.ui.project().part(P1).sound.params.algo().kinds().get(0);
    let mut b = Bench::new(budget_full());
    b.map(P1, 31, WAVE_A);
    b.ui.step_toast(60_000);
    b.pass(&[(31, 127)]);
    assert_eq!(b.ui.step_toast(0), full, "the CC toasts");
    assert_eq!(kind(&b), OpKind::Formant, "the value kept");
    // The encoder's turn, on the same Sound: the same refusal.
    screen::to_osc(&mut b.ui);
    screen::to_osc_sub(&mut b.ui, &ALGO_OP_PAGES[0]);
    b.ui.step_toast(60_000);
    feed(&mut b.ui, Input::turn(EncoderId::A, 1));
    assert_eq!(
        b.ui.step_toast(0),
        ToastStep::Idle,
        "the turn doesn't toast"
    );
    let shown = b.ui.held_choice().expect("NOIS is shown dimmed");
    assert_eq!(shown.held.code(), 17);
    assert_eq!(kind(&b), OpKind::Formant);
}

#[test]
fn cc_on_other_channel_ignored() {
    let mut b = Bench::algo();
    b.map(P1, 74, CUTOFF);
    assert_ne!(b.ch(P1), b.ch(P2));
    let (c1, c2) = (b.stored(P1, CUTOFF), b.stored(P2, CUTOFF));
    let rev = b.ui.project().rev();
    let ev = b.ev(P2, 74, 127);
    b.pass_with(vec![ev], None, PASS_MS, 0);
    for _ in 0..20 {
        b.pass_with(vec![], None, PASS_MS, 0);
    }
    assert_eq!(b.stored(P1, CUTOFF), c1);
    assert_eq!(b.stored(P2, CUTOFF), c2);
    assert_eq!(b.ui.project().rev(), rev, "nothing written");
}

#[test]
fn two_parts_one_channel_both_apply() {
    let mut b = Bench::algo();
    let ch = b.ch(P1);
    b.ui.project_mut().edit_part(P2).mix.channel = ch;
    b.map(P1, 74, CUTOFF);
    b.map(P2, 74, CUTOFF);
    b.pass(&[(74, 0)]);
    b.passes(10);
    assert_eq!(b.stored(P1, CUTOFF), spec(CUTOFF).min);
    assert_eq!(b.stored(P2, CUTOFF), spec(CUTOFF).min);
}

#[test]
fn ramps_reset_on_load() {
    let mut b = Bench::algo();
    b.map(P1, 74, CUTOFF);
    b.pass(&[(74, 0)]);
    b.pass(&[]);
    assert!(b.stored(P1, CUTOFF) > spec(CUTOFF).min, "mid-ramp");
    let src = PartSource {
        part: P1,
        from: PartFrom::Init(EngineType::Algo),
    };
    let t = b.ui.template();
    common::project::load_anyway(b.ui.project_mut(), t, src).unwrap();
    // The new Sound maps CC 74 too: only a reset ramp stays put.
    b.map(P1, 74, CUTOFF);
    let c = b.stored(P1, CUTOFF);
    let rev = b.ui.project().rev();
    b.passes(20);
    assert_eq!(b.stored(P1, CUTOFF), c, "the old ramp is gone");
    assert_eq!(b.ui.project().rev(), rev);
    // The last CC again is heard: the load forgot it.
    b.pass(&[(74, 0)]);
    b.passes(10);
    assert_eq!(b.stored(P1, CUTOFF), spec(CUTOFF).min);
}

#[test]
fn dead_entries_after_engine_switch() {
    let mut b = Bench::new(Sound::plain_init(EngineType::Modal));
    b.map(P1, 40, STRUCTURE);
    let map = b.ui.project().part(P1).sound.map;
    let swap = |b: &mut Bench, e| {
        let s = b.ui.project_mut().edit_part(P1).sound;
        **s = Sound::plain_init(e);
        s.map = map;
    };
    swap(&mut b, EngineType::Algo);
    assert_eq!(b.ui.project().part(P1).sound.map, map, "the entry kept");
    let before = b.ui.project().part(P1).sound.clone();
    let rev = b.ui.project().rev();
    b.pass(&[(40, 127)]);
    b.passes(10);
    assert!(b.ui.project().part(P1).sound.bits_eq(&before));
    assert_eq!(b.ui.project().rev(), rev, "no block touched");
    swap(&mut b, EngineType::Modal);
    b.pass(&[(40, 0)]);
    b.passes(10);
    assert_eq!(b.place(P1, STRUCTURE), 0.0, "back on MODAL, it applies");
}

#[test]
fn hand_wins() {
    let mut b = Bench::algo();
    b.map(P1, 74, CUTOFF);
    b.go_to_page(FILTER.id);
    b.pass(&[(74, 0)]);
    b.pass(&[]);
    let mid = b.stored(P1, CUTOFF);
    assert!(mid > spec(CUTOFF).min, "mid-ramp");
    b.pass_with(vec![], Some(Input::turn(EncoderId::F, 3)), 0, 0);
    let turned = b.stored(P1, CUTOFF);
    assert!(turned > mid, "F turns CUTOFF");
    b.passes(20);
    assert_eq!(b.stored(P1, CUTOFF), turned, "the hand's value stays");
}

#[test]
fn ring_keeps_the_last_value() {
    let mut b = Bench::algo();
    b.map(P1, 74, CUTOFF);
    let ring: CtrlRing = CtrlRing::new();
    let ctl = |e: CcEvent| {
        CtrlEvent::Ctl(
            e.channel,
            chimera_midi::ctl::Ctl::Cc {
                cc: chimera_midi::ctl::FreeCc::new(e.cc.get()).unwrap(),
                value: chimera_midi::value::U7::new(e.value).unwrap(),
            },
        )
    };
    for i in 0..CTRL_RING_LEN + 10 {
        ring.push(ctl(b.ev(P1, 74, (i % 100) as u8 + 20)));
    }
    assert_eq!(ring.dropped(), 10);
    b.now += PASS_MS;
    b.ui.hear_ccs(ring.drain(), Ms(b.now), true);
    ring.push(ctl(b.ev(P1, 74, 5)));
    b.now += PASS_MS;
    b.ui.hear_ccs(ring.drain(), Ms(b.now), true);
    for _ in 0..40 {
        b.pass(&[]);
    }
    let want = place_of(5);
    assert!(
        (b.place(P1, CUTOFF) - want).abs() < 1e-5,
        "{} != {want}",
        b.place(P1, CUTOFF)
    );
}
