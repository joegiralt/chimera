// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::console::{Gesture, Hand, Hands, KeyArg, Switch, TurnArg};
use chimera_hal::{ButtonId, EncoderId, Ms};

fn key(with: Option<ButtonId>, tap: ButtonId, hold_ms: u16) -> Gesture {
    Gesture::Key(KeyArg {
        with: with.map(Switch::Button),
        tap: Switch::Button(tap),
        hold_ms,
    })
}

fn held(h: Hand) -> Vec<ButtonId> {
    chimera_hal::ALL_BUTTONS
        .into_iter()
        .filter(|&b| h.holds(Switch::Button(b)))
        .collect()
}

#[test]
fn a_tap_is_down_60_ms_then_up_60() {
    let mut h = Hands::new();
    h.queue(key(None, ButtonId::Menu, 0)).unwrap();
    assert_eq!(held(h.step(Ms(1000))), [ButtonId::Menu]);
    assert_eq!(held(h.step(Ms(1059))), [ButtonId::Menu]);
    assert_eq!(held(h.step(Ms(1060))), []);
    assert!(!h.idle());
    assert_eq!(h.step(Ms(1120)), Hand::default());
    assert!(h.idle());
}

#[test]
fn a_combo_holds_the_first_around_the_second() {
    let mut h = Hands::new();
    h.queue(key(Some(ButtonId::Mix), ButtonId::Seq, 100))
        .unwrap();
    h.queue(key(None, ButtonId::B2, 0)).unwrap();
    use ButtonId::*;
    assert_eq!(held(h.step(Ms(0))), [Mix]);
    assert_eq!(held(h.step(Ms(60))), [Mix, Seq]);
    assert_eq!(held(h.step(Ms(159))), [Mix, Seq]);
    assert_eq!(held(h.step(Ms(160))), [Mix]);
    assert_eq!(held(h.step(Ms(220))), []);
    // The gap ends at 280: the next gesture starts on that lap.
    assert_eq!(held(h.step(Ms(279))), []);
    assert_eq!(held(h.step(Ms(280))), [B2]);
}

#[test]
fn a_turn_spreads_its_detents_and_catches_up_after_a_stall() {
    let mut h = Hands::new();
    let turn = |delta| {
        Gesture::Turn(TurnArg {
            enc: EncoderId::C,
            delta,
        })
    };
    h.queue(turn(-3)).unwrap();
    h.queue(turn(5)).unwrap();
    let c = |h: Hand| h.detents[EncoderId::C as usize];
    assert_eq!(h.step(Ms(0)).detents, [0, 0, -1, 0, 0, 0]);
    assert_eq!(c(h.step(Ms(10))), 0);
    assert_eq!(c(h.step(Ms(25))), -1);
    assert_eq!(c(h.step(Ms(90))), -1);
    assert_eq!(c(h.step(Ms(200))), 0);
    // 50 + 160: the next turn's first detent.
    assert_eq!(c(h.step(Ms(210))), 1);
    assert_eq!(c(h.step(Ms(400))), 4);
    assert_eq!(c(h.step(Ms(1000))), 0);
    assert!(h.idle());
}
