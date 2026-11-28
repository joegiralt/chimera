// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn saw_bench() -> common::sweep::Bench {
    use chimera_core::dsp::fx_bus::FxParams;
    use chimera_core::part::PartParams;
    use common::sweep::{Bench, Patch};
    let mut b = Bench::new(Patch::Probe, PartParams::default(), FxParams::OFF);
    b.edit_sound(|s| {
        s.params.algo = chimera_core::dsp::algo::params::AlgoParams::single(WaveId::SAW);
        s.params.filter.cutoff = 900.0;
        s.params.filter.resonance = 0.2;
    });
    b
}

/// Events at `events`: none clicks (`Tape::click`).
fn no_clicks(tape: &common::sweep::Tape, events: &[usize]) {
    for (i, &e) in events.iter().enumerate() {
        let prev = if i == 0 { 0 } else { events[i - 1] };
        let next = events.get(i + 1).copied().unwrap_or(usize::MAX);
        let c = tape.click(0, e, (prev, next), true);
        assert!(c.is_none(), "event {i} at block {e}: click ×{c:?}");
    }
}

#[test]
fn qm_from_a_stepped_lfo_square_does_not_click() {
    use chimera_core::dsp::lfo::LfoShape;
    const START: usize = 100;
    let mut b = saw_bench();
    b.edit_sound(|s| {
        let l = &mut s.params.lfos[0];
        (l.shape, l.rate, l.sync, l.phase_offset) = (LfoShape::Square as u8, 4.0, 1, 0.0);
        assert!(repatch(s, JackSlot::Qm, Jack::Mod(ModSource::Lfo1)));
        set_jack_amount(s, JackSlot::Qm, 127);
    });
    let mut tape = common::sweep::Tape::default();
    for _ in 0..START {
        b.render(&mut tape);
    }
    b.note(45, Some(100));
    // The square flips every 125 ms: 93.75 blocks.
    let events: Vec<usize> = (1..12)
        .map(|k| START + (k as f32 * 93.75) as usize)
        .collect();
    for _ in 0..12 * 94 + 40 {
        b.render(&mut tape);
    }
    no_clicks(&tape, &events);
}

#[test]
fn repatching_mid_note_does_not_click() {
    const START: usize = 120;
    const EVERY: usize = 150; // 200 ms
    let mut b = saw_bench();
    b.edit_sound(|s| {
        set_jack_amount(s, JackSlot::Fm3, 50);
        set_jack_amount(s, JackSlot::Qm, 60);
    });
    b.note(45, Some(100));
    let mut tape = common::sweep::Tape::default();
    let (fm3, qm) = (Jack::FM3_CHOICES, Jack::QM_CHOICES);
    let mut events = Vec::new();
    for blk in 0..START + 12 * EVERY + 60 {
        if blk >= START && (blk - START).is_multiple_of(EVERY) && events.len() < 12 {
            let n = events.len() + 1;
            b.edit_sound(|s| {
                if n % 2 == 1 {
                    assert!(repatch(s, JackSlot::Fm3, fm3[(n / 2 + 1) % 6]));
                } else {
                    assert!(repatch(s, JackSlot::Qm, qm[(n / 2 + 3) % 8]));
                }
            });
            events.push(blk);
        }
        b.render(&mut tape);
    }
    no_clicks(&tape, &events);
}

/// A jack on OP 5 or OP 6 off ALGO acts as its default (L-new-2).
#[test]
fn a_tap_jack_off_algo_is_its_default() {
    use chimera_core::taps::TapOp;
    for (slot, d) in [
        (JackSlot::Fm3, Jack::Mod(ModSource::Lfo1)),
        (JackSlot::Qm, Jack::Mod(ModSource::Env3)),
    ] {
        assert_eq!(slot.default(), d);
        let t = Jack::Tap(TapOp::Op6);
        assert_eq!(t.effective(EngineType::Modal, d), d);
        assert_eq!(t.effective(EngineType::Algo, d), t);
        assert_eq!(
            Jack::Mod(ModSource::Vel).effective(EngineType::Modal, d),
            Jack::Mod(ModSource::Vel)
        );
    }
    let mut s = Sound::plain_init(EngineType::Modal);
    assert!(s.params.filter.set_fm3_src(Jack::Tap(TapOp::Op5)));
    s.mod_state
        .set_fixed(ModSource::Lfo1.index(), FixedCol::Freq, 21);
    assert_eq!(jack_amount(&s, JackSlot::Fm3), 21);
    assert_eq!(TapOp::Op5.op_index(), 4);
    assert_eq!(TapOp::Op6.op_index(), 5);
    assert_eq!((TapOp::Op5.tag(), TapOp::Op6.tag()), ("OP5", "OP6"));
}

/// The jacks are patching, not sound: not in the sweep.
#[test]
fn the_jacks_are_not_swept() {
    let reg = common::sweep::registry(false);
    assert!(!reg.iter().any(|p| p.block == BlockRef::Filter
        && (p.spec.id == FilterParams::FM3_IN || p.spec.id == FilterParams::QM_IN)));
    assert!(
        reg.iter()
            .any(|p| p.block == BlockRef::Filter && p.spec.id == FilterParams::VOICE)
    );
}
