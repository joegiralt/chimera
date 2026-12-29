// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// TAPE MODEL changing every pass, by a mapped CC and by the hand, beside
/// ramping CC knobs: a MODEL's defaults count, so no publish carries more
/// than `MOVES - 1` knob moves, and the knobs still arrive.
#[test]
fn model_changes_never_overflow_a_publish() {
    use chimera_core::ui::block_registry::TAPE_DECK;
    let mut b = Bench::new(Sound::plain_init(EngineType::Tape));
    let knobs: Vec<&Knob> = KNOBS
        .iter()
        .filter(|k| {
            k.spec.kind == ParamKind::Continuous
                && k.addr.block != BlockRef::TapeEngine
                && k.addr.block.voice_reads()
                && Mappable::new(k.addr).is_some_and(|m| m.live(EngineType::Tape))
        })
        .take(8)
        .collect();
    assert!(knobs.len() >= 5);
    for (i, k) in knobs.iter().enumerate() {
        b.map(P1, 20 + i as u8, k.addr);
        let s = b.ui.project_mut().edit_part(P1).sound;
        let mut blk = s.params.block_mut(k.addr.block).unwrap();
        blk.set(k.addr.param, k.spec.denormalize(0.0));
    }
    b.map(P1, 30, MODEL);
    b.publish();
    b.reset_most();
    b.go_to_page(TAPE_DECK.id);
    let n = 400;
    for t in 0..=n {
        let v = (127 * t / n) as u8;
        let mut ccs: Vec<_> = (0..knobs.len())
            .map(|i| b.ev(P1, 20 + i as u8, v))
            .collect();
        // STRETCH and PING-PONG: two knob defaults differ.
        ccs.push(b.ev(P1, 30, if t % 2 == 0 { 64 } else { 127 }));
        // The hand turns MODEL every third pass, the CC the others.
        let turn = (t % 3 == 0).then(|| Input::turn(EncoderId::A, if t % 2 == 0 { 1 } else { -1 }));
        b.pass_with(ccs, turn, PASS_MS, PASS_BLOCKS);
        assert!(
            (b.most as usize) < MOVES,
            "pass {t}: a publish of {} moves",
            b.most
        );
    }
    b.passes(300);
    for k in &knobs {
        assert_eq!(b.place(P1, k.addr), 1.0, "{:?} arrives", k.addr);
    }
}

/// The audio takes every move published since it last took one: two UI
/// passes with no block between, the hand turning in the second, then a
/// block. The CCs left room for what was in flight, so the block never
/// takes more than `MOVES`.
#[test]
fn two_passes_in_one_block_never_overflow() {
    let mut b = Bench::algo();
    let knobs = eight_knobs();
    for (i, k) in knobs.iter().enumerate() {
        b.map(P1, 20 + i as u8, k.addr);
    }
    b.go_to_page(FILTER.id);
    b.publish();
    b.note();
    b.reset_most();
    for v in [0, 127, 0] {
        // Heard, so the next passes' ramps write every knob.
        let ccs = (0..knobs.len())
            .map(|i| b.ev(P1, 20 + i as u8, v))
            .collect();
        b.pass_with(ccs, None, PASS_MS, PASS_BLOCKS);
        b.pass_with(vec![], None, PASS_MS, 0);
        let turn = Input::turn(EncoderId::E, 1);
        b.pass_with(vec![], Some(turn), PASS_MS, 0);
        b.render();
        assert!(b.most as usize <= MOVES, "a block took {} moves", b.most);
        assert!(b.most as usize >= MOVES - 1, "the budget is spent");
    }
}

/// A CC in the pass that queues a LOAD (spec § 1): dropped, so the load's
/// witness holds and the project loads.
#[test]
fn a_cc_beside_a_queued_load_is_dropped() {
    let mut s = MemStore::new(1);
    let f = screen::put(&mut s, "NEXT");
    let mut ui = Box::new(crate::screen::stack_ui());
    let ch = ui.project().part(P1).mix.channel;
    let ev = |v| CcEvent {
        channel: ch,
        cc: Cc::new(74).unwrap(),
        value: v,
    };
    // INIT's CC 74 heard: CUTOFF ramps from the next pass.
    ui.hear_ccs(core::iter::once(ev(0)), Ms(1_000), true);
    let mut r = screen::Rig::new(&mut ui, s);
    r.to(&["PROJECT", "LOAD PROJECT"]);
    let l = r.ui.listing();
    let i = (0..l.len())
        .find(|&i| l.entry(i).unwrap().file() == f)
        .expect("listed");
    r.bar_to(i);
    // As the shells: the key queues the load, the CCs, then the card.
    screen::tap(r.ui, ButtonId::Edit);
    assert!(r.ui.job_queued_for_test());
    r.ui.hear_ccs(core::iter::once(ev(127)), Ms(1_010), true);
    r.work();
    assert_eq!(r.ui.project().meta().file(), Some(f), "loaded");
}

/// A CC steps op A's WAVE off FRMT on the active Part: the chain loses
/// its FRMT page, and the page is kept by id as the same encoder turn
/// keeps it.
#[test]
fn a_stepped_cc_keeps_the_page_as_a_turn_does() {
    use chimera_core::ui::midi::ramp::bin;
    let on_op_a = || {
        let mut s = Sound::plain_init(EngineType::Algo);
        s.params
            .algo_mut()
            .expect("an ALGO Sound")
            .try_set_kind(0, OpKind::Formant)
            .unwrap();
        let mut b = Bench::new(s);
        screen::to_osc(&mut b.ui);
        screen::to_osc_sub(&mut b.ui, &ALGO_OP_PAGES[0]);
        b
    };
    let kind = |b: &Bench| b.ui.project().part(P1).sound.params.algo().kinds().get(0);
    let chain = |b: &Bench| PartChain::of(&b.ui.project().part(P1).sound);
    let mut turned = on_op_a();
    assert_eq!(chain(&turned), PartChain::AlgoFormant);
    feed(&mut turned.ui, Input::turn(EncoderId::A, -1));
    assert_eq!(chain(&turned), PartChain::Algo, "FRMT's page gone");
    let mut cc = on_op_a();
    cc.map(P1, 31, WAVE_A);
    let s = spec(WAVE_A);
    let steps = (s.max - s.min) as u16 + 1;
    let at = (cc.stored(P1, WAVE_A) - s.min) as u16;
    let v = (0..=127u8)
        .find(|&v| bin(v, steps, 0, 255, at) == at - 1)
        .unwrap();
    cc.pass(&[(31, v)]);
    assert_eq!(kind(&cc), kind(&turned));
    assert_eq!(cc.ui.page_def().id, ALGO_OP_PAGES[0].id, "kept by id");
    assert_eq!(cc.ui.location(), turned.ui.location());
    assert_eq!(cc.ui.page(), turned.ui.page());
}
