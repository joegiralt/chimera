// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// INIT's default map (spec § 9): LEVEL, PAN, the sends and the wheel's
/// DEPTH each ramp to their CC.
#[test]
fn init_default_map_moves_its_targets() {
    use chimera_core::params::OutParams;
    use chimera_core::part::PartParams;
    let mut b = Bench::new(Sound::init(EngineType::Algo));
    b.note();
    for (cc, a) in [
        (7, ParamAddr::new(BlockRef::Part, PartParams::LEVEL)),
        (10, ParamAddr::new(BlockRef::Part, PartParams::PAN)),
        (91, ParamAddr::new(BlockRef::Out, OutParams::SEND3)),
        (93, ParamAddr::new(BlockRef::Out, OutParams::SEND1)),
    ] {
        ramps_up(&mut b, cc, a);
    }
}

/// MIX + SEQ pressed and let go: arms learn, or ends its sensing.
fn mix_seq(b: &mut Bench) {
    feed(
        &mut b.ui,
        Input::chord(ButtonId::Mix, ButtonId::Seq).at(10_000),
    );
    feed(
        &mut b.ui,
        Input::release(ButtonId::Seq)
            .and_held(ButtonId::Mix)
            .at(10_100),
    );
    feed(&mut b.ui, Input::release(ButtonId::Mix).at(10_133));
}

/// MIX + SEQ, then a turn moves the focus to cell `i`: armed on it.
fn arm_on(b: &mut Bench, i: usize) {
    use chimera_core::ui::learn::Learn;
    mix_seq(b);
    let e = [
        EncoderId::A,
        EncoderId::B,
        EncoderId::C,
        EncoderId::D,
        EncoderId::E,
        EncoderId::F,
    ][i];
    feed(&mut b.ui, Input::turn(e, 1));
    assert!(matches!(b.ui.learn(), Learn::Armed { .. }));
    assert_eq!(b.ui.focused_slot(), i);
}

/// Learn end to end on a MODAL and an ALGO cell: armed on the cell, its
/// CC maps it, and the CC then ramps it.
#[test]
fn learned_cells_ramp() {
    use chimera_core::ui::block_registry::{ALGO_LEVEL, MODAL_1};
    let bright = ParamAddr::new(BlockRef::Modal, ModalParams::BRIGHT);
    let mut b = Bench::new(Sound::init(EngineType::Modal));
    b.go_to_page(MODAL_1.id);
    arm_on(&mut b, 2);
    b.pass(&[(40, 0)]);
    // Learn senses the kind till MIX + SEQ ends it (phase 1 § 6.3).
    mix_seq(&mut b);
    let map = b.ui.project().part(P1).sound.map;
    assert!(
        map.targets_of(&MapInput::cc(40).unwrap())
            .any(|(_, e)| e.target.addr() == bright)
    );
    b.passes(20);
    ramps_up(&mut b, 40, bright);

    let level = ParamAddr::new(BlockRef::AlgoOp(Op::A), AlgoOpParams::LEVEL);
    let mut b = Bench::new(Sound::init(EngineType::Algo));
    screen::to_osc(&mut b.ui);
    screen::to_osc_sub(&mut b.ui, &ALGO_LEVEL);
    arm_on(&mut b, 0);
    b.pass(&[(41, 0)]);
    mix_seq(&mut b);
    let map = b.ui.project().part(P1).sound.map;
    assert!(
        map.targets_of(&MapInput::cc(41).unwrap())
            .any(|(_, e)| e.target.addr() == level)
    );
    b.pass(&[(41, 0)]);
    b.passes(20);
    ramps_up(&mut b, 41, level);
}
