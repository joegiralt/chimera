// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// DIN's and USB's control rings drained in one pass, as the board does
/// (`CtrlPorts::drain`): 8 mapped knobs swept 0→127, half heard on each
/// port, never more than `MOVES - 1` moves a publish, and every knob
/// arrives.
#[test]
fn both_rings_share_one_budget() {
    let mut b = Bench::algo();
    let knobs = eight_knobs();
    for (i, k) in knobs.iter().enumerate() {
        b.map(P1, 20 + i as u8, k.addr);
        let s = b.ui.project_mut().edit_part(P1).sound;
        let mut blk = s.params.block_mut(k.addr.block).unwrap();
        blk.set(k.addr.param, k.spec.denormalize(0.0));
    }
    b.publish();
    b.note();
    b.reset_most();
    let ports: CtrlPorts<CTRL_USB_LEN> = CtrlPorts::new();
    let n = 500;
    for t in 0..=n {
        let v = (127 * t / n) as u8;
        for i in 0..knobs.len() {
            let e = b.ev(P1, 20 + i as u8, v);
            let ctl = CtrlEvent::Ctl(
                e.channel,
                chimera_midi::ctl::Ctl::Cc {
                    cc: chimera_midi::ctl::FreeCc::new(e.cc.get()).unwrap(),
                    value: chimera_midi::value::U7::new(v).unwrap(),
                },
            );
            if i % 2 == 0 {
                ports.din.push(ctl)
            } else {
                ports.usb.push(ctl)
            };
        }
        b.now += PASS_MS;
        b.ui.hear_ccs(ports.drain(), Ms(b.now), b.taken);
        b.publish();
        for _ in 0..PASS_BLOCKS {
            b.render();
        }
    }
    assert_eq!(b.most as usize, MOVES - 1, "a publish of {} moves", b.most);
    b.passes(200);
    for k in &knobs {
        assert_eq!(b.place(P1, k.addr), 1.0, "{:?} arrives", k.addr);
    }
}

/// A mapped CC on TAPE MODEL writes its machine's defaults, as the
/// encoder's turn does (`machine_edit`, private #381): the deck and ENV 1 land
/// where the same MODEL set by hand leaves them, not where they were.
#[test]
fn a_cc_on_model_writes_its_machines_defaults() {
    let odd = |b: &mut Bench| {
        let s = b.ui.project_mut().edit_part(P1).sound;
        let mut t = s.params.block_mut(BlockRef::TapeEngine).unwrap();
        for sp in t.specs() {
            if sp.id != MODEL.param {
                t.set(sp.id, sp.denormalize(0.37));
            }
        }
    };
    let mut by_cc = Bench::new(Sound::plain_init(EngineType::Tape));
    odd(&mut by_cc);
    by_cc.map(P1, 30, MODEL);
    let before = by_cc.stored(P1, MODEL);
    by_cc.pass(&[(30, 127)]);
    by_cc.passes(4);
    let model = by_cc.stored(P1, MODEL);
    assert_ne!(model, before, "the CC moved MODEL");

    let mut by_hand = Bench::new(Sound::plain_init(EngineType::Tape));
    odd(&mut by_hand);
    assert!(by_hand.ui.edit_to(P1, MODEL, model));
    let deck = |b: &Bench| {
        let s = &b.ui.project().part(P1).sound;
        (*s.params.tape(), format!("{:?}", s.params.envelopes[0]))
    };
    let (cc, hand) = (deck(&by_cc), deck(&by_hand));
    assert!(cc.0 == hand.0, "the machine's defaults, as by hand");
    assert_eq!(cc.1, hand.1, "ENV 1's, as by hand");
    let mut untouched = Bench::new(Sound::plain_init(EngineType::Tape));
    odd(&mut untouched);
    assert!(deck(&untouched).0 != cc.0, "the defaults moved knobs");
}

/// private #524: SCRUB's FINGER is the hand on POSITION: a jog stops the ramp a
/// mapped CC had running, so the CC never fights the reel.
#[test]
fn a_jog_stops_a_position_ramp() {
    use chimera_core::dsp::tape_engine::{TapeEngineParams, TapeMachine};
    use chimera_core::ui::block_registry::TAPE_DECK;
    const POSITION: ParamAddr = ParamAddr::new(BlockRef::TapeEngine, TapeEngineParams::POSITION);
    let mut s = Sound::plain_init(EngineType::Tape);
    s.params.tape_mut().expect("a TAPE Sound").machine = TapeMachine::Scrub;
    s.params.tape_mut().expect("a TAPE Sound").position = 0.0;
    let mut b = Bench::new(s);
    b.map(P1, 40, POSITION);
    b.go_to_page(TAPE_DECK.id);
    b.pass(&[(40, 0)]);
    b.passes(40);
    b.pass(&[(40, 127)]);
    let ramping = b.stored(P1, POSITION);
    assert!(ramping < 1.0, "the ramp is under way: {ramping}");
    // B is FINGER on SCRUB's DECK: a detent back, then let go.
    b.pass_with(
        vec![],
        Some(Input::turn(EncoderId::B, -1)),
        PASS_MS,
        PASS_BLOCKS,
    );
    b.passes(400);
    let rest = b.stored(P1, POSITION);
    assert!(rest < 0.9, "the reel stands where the jog left it: {rest}");
}
