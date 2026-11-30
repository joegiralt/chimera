// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The bus bills the effects awake (ADR 0361): what an effect at rest frees
//! goes to voices, and one woken with the pool full never runs beside the
//! voices its wake sheds.
#![cfg(not(feature = "master-tape"))]

mod common;

use chimera_core::budget::CONTROL_RESERVE;
use chimera_core::dsp::SendLevel;
use chimera_core::dsp::fx_bus::awake::{Fx, FxSet};
use chimera_core::dsp::fx_bus::{FxBus, FxParams};
use chimera_core::hw::{AUDIO_BUDGET_PERCENT, CPU_HZ_REV_V, SampleBudget};
use chimera_core::params::{EngineType, ParamSnapshot};
use common::InstRig;

/// Blocks for a fresh bus nothing sends to to come to rest: the reverb's
/// ring, the longest, and one to bill it.
const REST: usize = 730;

/// A rig on Part 1's VA, every effect asleep, with room for `hz`.
fn rested(hz: u32) -> InstRig {
    let mut rig = InstRig::with_budget(SampleBudget::for_cpu(hz));
    *rig.shared.parts[0].params = ParamSnapshot::for_engine(EngineType::Va);
    rig.shared.fx = FxParams::DEFAULT;
    rig.render(REST);
    assert_eq!(rig.fx.resting(), FxSet::ALL, "not at rest");
    assert_eq!(
        rig.inst.bus_cost(),
        FxBus::awake_cost(FxSet::EMPTY),
        "billed awake"
    );
    rig
}

/// Fourteen keys held on Part 1, past the pool.
fn chord(rig: &mut InstRig) {
    for note in 48..62 {
        rig.note_on(0, note);
        rig.render(1);
    }
    rig.render(8);
}

fn sounding(rig: &InstRig) -> usize {
    rig.inst.sounding()
}

/// Everything that sounds, fades too, with what is reserved beside it.
fn booked(rig: &InstRig) -> u32 {
    rig.inst.bus_cost().0
        + CONTROL_RESERVE.0
        + rig.inst.part_terms_now().0
        + rig.inst.allocator().sounding_cost().0
}

fn budget(rig: &InstRig) -> u32 {
    rig.inst.allocator().budget().as_cost().0
}

#[test]
fn a_bus_asleep_gives_va_its_tenth_voice_and_takes_it_back() {
    let mut rig = rested(CPU_HZ_REV_V);
    chord(&mut rig);
    assert_eq!(sounding(&rig), 10);
    // Every effect on, with no note played since: one voice fades for it.
    rig.shared.parts[0].params.out.sends = [SendLevel::new(0.5); 3];
    rig.render(8);
    assert_eq!(rig.inst.bus_cost(), FxBus::COST);
    assert_eq!(sounding(&rig), 9);
    assert!(booked(&rig) <= budget(&rig), "over the budget awake");
}

/// Another Part's send counts, sounding or not: its first note wakes nothing
/// unbilled.
#[test]
fn a_silent_parts_send_is_billed() {
    let mut rig = rested(CPU_HZ_REV_V);
    rig.shared.parts[4].params.out.sends[Fx::Reverb as usize] = SendLevel::new(0.5);
    rig.render(1);
    let on = FxSet::EMPTY.with(Fx::Reverb);
    assert_eq!(rig.inst.bus_cost(), FxBus::awake_cost(on));
    assert!(rig.inst.held_sends().is_empty(), "held beside nothing");
}

/// Each effect woken alone and all at once, the pool full: its send stays
/// shut, its state at rest, till what sounds fits its bill; then it opens.
#[test]
fn a_wake_with_the_pool_full_waits_for_its_room() {
    let one = |fx| FxSet::EMPTY.with(fx);
    for woken in [one(Fx::Chorus), one(Fx::Delay), one(Fx::Reverb), FxSet::ALL] {
        // No slack: a budget the chord fills to the cycle.
        let full = {
            let mut rig = rested(CPU_HZ_REV_V);
            chord(&mut rig);
            booked(&rig)
        };
        let hz = u64::from(full) * 4_800_000 / u64::from(AUDIO_BUDGET_PERCENT);
        let mut rig = rested(hz as u32 + 480_000 / AUDIO_BUDGET_PERCENT);
        chord(&mut rig);
        let before = sounding(&rig);
        for fx in Fx::ALL {
            if woken.contains(fx) {
                rig.shared.parts[0].params.out.sends[fx as usize] = SendLevel::new(1.0);
            }
        }
        let mut waited = 0;
        loop {
            rig.render(1);
            assert_eq!(rig.inst.bus_cost(), FxBus::awake_cost(woken));
            if rig.inst.held_sends().is_empty() {
                break;
            }
            assert_eq!(rig.inst.held_sends(), woken);
            assert_eq!(rig.fx.resting(), FxSet::ALL, "ran while held");
            waited += 1;
            assert!(waited < 8, "{woken:?} never opened");
        }
        assert!(waited > 0, "{woken:?} opened over the budget");
        assert!(booked(&rig) <= budget(&rig), "{woken:?}");
        assert!(sounding(&rig) < before, "{woken:?} shed nothing");
        // The delay's REV SEND is 0: each wakes itself alone.
        rig.render(4);
        assert_eq!(
            rig.fx.resting(),
            FxSet::ALL.without(woken),
            "{woken:?} opened"
        );
    }
}

/// With room for it a wake waits for nothing: bit for bit what a budget
/// with no end plays.
#[test]
fn a_wake_with_room_is_bit_for_bit_unbilled() {
    let play = |hz| {
        let mut rig = rested(hz);
        for note in [48, 55, 60] {
            rig.note_on(0, note);
        }
        rig.render(40);
        rig.shared.parts[0].params.out.sends = [SendLevel::new(0.7); 3];
        let mut out = Vec::new();
        for _ in 0..200 {
            rig.render(1);
            assert!(rig.inst.held_sends().is_empty(), "held with room");
            out.extend(rig.out().iter().flatten().map(|s| s.to_bits()));
        }
        out
    };
    assert!(play(CPU_HZ_REV_V) == play(u32::MAX), "the budget was heard");
}

/// Sends, settings and notes at random: no block runs an effect the bus
/// didn't bill, and what sounds is back within the budget once its fades end.
#[test]
fn no_block_runs_an_effect_unbilled() {
    let mut rng = 0x5eed_1234u32;
    let mut next = |below: u32| {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        rng % below
    };
    let mut rig = rested(CPU_HZ_REV_V);
    let mut slept = [0; 3];
    for block in 0..24_000 {
        // Long quiet stretches, so every effect rests and wakes again.
        let quiet = block % 8_000 > 1_200;
        if next(40) == 0 {
            let part = &mut rig.shared.parts[next(2) as usize];
            let level = if quiet || next(3) == 0 { 0.0 } else { 0.6 };
            part.params.out.sends[next(3) as usize] = SendLevel::new(level);
        }
        if quiet {
            for part in &mut rig.shared.parts {
                part.params.out.sends = [SendLevel::OFF; 3];
            }
        }
        if next(60) == 0 {
            rig.shared.fx.delay.rev_send = SendLevel::new(if next(2) == 0 { 0.0 } else { 0.5 });
            rig.shared.fx.chorus.mix = next(100) as f32 / 100.0;
            rig.shared.fx.delay.time_ms = 20.0 + next(400) as f32;
            // A SIZE move restarts a ringing ring's count toward rest.
            if !quiet || rig.fx.resting().contains(Fx::Reverb) {
                rig.shared.fx.reverb.size = next(100) as f32 / 100.0;
            }
        }
        if next(12) == 0 {
            let (ch, note) = (next(2) as u8, 40 + next(40) as u8);
            if quiet || next(3) == 0 {
                rig.note_off(ch, note);
            } else {
                rig.note_on(ch, note);
            }
        }
        rig.render(1);
        let ran = FxSet::ALL.without(rig.fx.resting());
        assert!(
            rig.inst.bus_cost() >= FxBus::awake_cost(ran),
            "block {block}: {ran:?} ran, {:?} billed",
            rig.inst.bus_cost()
        );
        for (blocks, fx) in slept.iter_mut().zip(Fx::ALL) {
            *blocks += usize::from(!ran.contains(fx));
        }
    }
    assert!(
        slept.iter().all(|&blocks| blocks > 1_000),
        "slept {slept:?} blocks"
    );
}
