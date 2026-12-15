// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The bus bills the effects awake (ADR 0361): what an effect at rest frees
//! goes to voices, and one woken with the pool full never runs beside the
//! voices its wake sheds.
#![cfg(not(feature = "master-tape"))]

mod common;

use chimera_core::MidiNote;
use chimera_core::budget::CONTROL_RESERVE;
use chimera_core::dsp::SendLevel;
use chimera_core::dsp::delay::{DelayParams, DelayType};
use chimera_core::dsp::fx_bus::awake::{Fx, FxSet, bus_cost};
use chimera_core::dsp::fx_bus::{FxBus, FxParams};
use chimera_core::dsp::reverb::ReverbType;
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
    assert_eq!(rig.inst.bus_cost(), bus_cost(FxSet::EMPTY), "billed awake");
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
    fixed(rig) + rig.inst.allocator().sounding_cost().0
}

/// What is reserved beside the voices.
fn fixed(rig: &InstRig) -> u32 {
    rig.inst.bus_cost().0 + CONTROL_RESERVE.0 + rig.inst.part_terms_now().0
}

fn budget(rig: &InstRig) -> u32 {
    rig.inst.allocator().budget().as_cost().0
}

#[test]
fn a_bus_asleep_gives_va_its_eleventh_voice_and_takes_it_back() {
    let mut rig = rested(CPU_HZ_REV_V);
    chord(&mut rig);
    assert_eq!(sounding(&rig), 11);
    // Every effect on, with no note played since: one voice fades for it.
    rig.shared.parts[0].params.out.sends = [SendLevel::new(0.5); 3];
    rig.render(8);
    assert_eq!(rig.inst.bus_cost(), FxBus::COST);
    assert_eq!(sounding(&rig), 10);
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
    assert_eq!(rig.inst.bus_cost(), bus_cost(on));
    assert!(rig.inst.held_sends().is_empty(), "held beside nothing");
}

/// A rig whose chord fills its budget to the cycle, the bus asleep.
fn full() -> InstRig {
    full_after(|_| {}, 1)
}

/// The same once `set` has set it up, `blocks` after the chord.
fn full_after(set: impl Fn(&mut InstRig), blocks: usize) -> InstRig {
    let fill = |hz| {
        let mut rig = rested(hz);
        set(&mut rig);
        rig.render(12);
        chord(&mut rig);
        rig.render(blocks);
        rig
    };
    let filled = booked(&fill(CPU_HZ_REV_V));
    fill(hz_for(filled))
}

/// The clock whose share is `cycles` a sample.
fn hz_for(cycles: u32) -> u32 {
    let hz = u64::from(cycles) * 4_800_000 / u64::from(AUDIO_BUDGET_PERCENT);
    hz as u32 + 480_000 / AUDIO_BUDGET_PERCENT
}

fn open_send(rig: &mut InstRig, part: usize, fx: Fx, level: f32) {
    rig.shared.parts[part].params.out.sends[fx as usize] = SendLevel::new(level);
}

/// A send closed while its effect is held leaves it at rest: nothing is
/// heard, no tail is billed (private #504's review, M1).
#[test]
fn a_send_closed_while_held_never_wakes_its_effect() {
    for fx in Fx::ALL {
        let mut rig = full();
        open_send(&mut rig, 0, fx, 1.0);
        rig.render(2);
        assert!(rig.inst.held_sends().contains(fx), "{fx:?} not held");
        open_send(&mut rig, 0, fx, 0.0);
        for block in 0..60 {
            rig.render(1);
            assert_eq!(rig.fx.resting(), FxSet::ALL, "{fx:?} woke at {block}");
        }
        assert_eq!(rig.inst.bus_cost(), bus_cost(FxSet::EMPTY));
    }
}

/// A knob turned without end holds no send shut: its glide never sheds, so
/// it isn't counted against the hold (M2).
#[test]
fn a_hold_ends_under_a_steady_knob() {
    let chord = |rig: &mut InstRig| {
        for note in [48, 52, 55, 59, 62, 65] {
            rig.note_on(0, note);
        }
        rig.render(12);
    };
    // The chord and the reverb awake fit, the chord's glides beside them
    // don't: nothing is shed.
    let mut filled = rested(CPU_HZ_REV_V);
    chord(&mut filled);
    let reverb = bus_cost(FxSet::EMPTY.with(Fx::Reverb));
    let fits = booked(&filled) - filled.inst.bus_cost().0 + reverb.0 + 10;
    let mut rig = rested(hz_for(fits));
    chord(&mut rig);
    let turn = |rig: &mut InstRig, block: usize| {
        let filter = &mut rig.shared.parts[0].params.filter;
        filter.cutoff = [500.0, 4_000.0][block % 2];
        filter.resonance = [0.2, 0.7][block % 2];
        rig.render(1);
    };
    for block in 0..20 {
        turn(&mut rig, block);
    }
    let glides: u32 = rig
        .inst
        .allocator()
        .slots()
        .iter()
        .map(|s| s.glide().0)
        .sum();
    assert!(glides > 0, "nothing glides");
    open_send(&mut rig, 0, Fx::Reverb, 1.0);
    for block in 0..12 {
        turn(&mut rig, block);
    }
    assert!(rig.inst.held_sends().is_empty(), "still held");
    assert!(!rig.fx.resting().contains(Fx::Reverb), "unheard");
}

/// REV SEND raised under a delay that sounds holds the reverb as its send
/// does (M3).
#[test]
fn rev_send_waits_for_its_reverbs_room() {
    // Past the delay's first repeat, so its return sounds.
    let mut rig = full_after(|rig| open_send(rig, 0, Fx::Delay, 1.0), 400);
    assert!(rig.fx.resting().contains(Fx::Reverb), "reverb awake");
    rig.shared.fx.delay.rev_send = SendLevel::FULL;
    rig.render(1);
    assert!(rig.inst.held_sends().contains(Fx::Reverb), "not held");
    assert!(rig.fx.resting().contains(Fx::Reverb), "ran unheld");
    rig.render(12);
    assert!(rig.inst.held_sends().is_empty(), "never opened");
    assert!(!rig.fx.resting().contains(Fx::Reverb), "never heard");
    assert!(booked(&rig) <= budget(&rig), "over the budget awake");
}

/// TYPE GRAIN runs with nothing sent: from rest it waits for its room too.
#[test]
fn grain_waits_for_its_room() {
    for sent in [false, true] {
        // Sent: by a Part that plays nothing, so billed and at rest.
        let mut rig = full_after(
            |rig| open_send(rig, 3, Fx::Delay, if sent { 0.5 } else { 0.0 }),
            1,
        );
        rig.shared.fx.delay = rig
            .shared
            .fx
            .delay
            .with(DelayParams::TYPE, DelayType::Grain.value());
        rig.render(1);
        assert!(rig.fx.resting().contains(Fx::Delay), "ran unheld, {sent}");
        rig.render(12);
        assert!(!rig.fx.resting().contains(Fx::Delay), "never ran, {sent}");
        assert!(booked(&rig) <= budget(&rig), "over the budget, {sent}");
    }
}

/// A note that lands in the block a send opens is judged on that block's
/// bus: never admitted, then shed for it (M4).
#[test]
fn a_note_with_a_wake_is_judged_on_the_risen_bus() {
    let mut rig = full();
    // One voice's room, which the bus then takes.
    rig.inst.steal_for_test(0);
    rig.render(8);
    open_send(&mut rig, 0, Fx::Reverb, 1.0);
    rig.note_on(0, 70);
    let took = |rig: &InstRig| {
        rig.inst
            .allocator()
            .slots()
            .iter()
            .find(|s| s.note() == MidiNote::new(70))
            .map(|s| s.dying())
    };
    let at_note = took(&rig);
    rig.render(1);
    let live: u32 = rig
        .inst
        .allocator()
        .slots()
        .iter()
        .filter(|s| !s.dying())
        .map(|s| s.cost().0)
        .sum();
    assert!(
        fixed(&rig) + live <= budget(&rig),
        "not shed in its own block"
    );
    if at_note == Some(false) {
        assert_eq!(took(&rig), Some(false), "admitted, then killed");
    }
}

/// A silent Part's Sound swapped for one that sends elsewhere bills the new
/// send alone: its old one feeds nothing while it closes. A voice both
/// would have kept stays (the second review's m2).
#[test]
fn a_silent_parts_closing_send_takes_no_voice() {
    let swaps =
        bus_cost(FxSet::EMPTY.with(Fx::Reverb)).0 - bus_cost(FxSet::EMPTY.with(Fx::Chorus)).0;
    for beside_a_key in [false, true] {
        let set = |rig: &mut InstRig| open_send(rig, 3, Fx::Chorus, 0.5);
        let filled = booked(&full_after(set, 1));
        let mut rig = rested(hz_for(filled + swaps));
        set(&mut rig);
        rig.render(12);
        chord(&mut rig);
        rig.render(1);
        let before = sounding(&rig);
        open_send(&mut rig, 3, Fx::Chorus, 0.0);
        open_send(&mut rig, 3, Fx::Reverb, 0.5);
        if beside_a_key {
            rig.note_off(5, 60);
        }
        rig.render(8);
        assert_eq!(sounding(&rig), before, "a voice went, key {beside_a_key}");
        assert_eq!(rig.inst.bus_cost(), bus_cost(FxSet::EMPTY.with(Fx::Reverb)));
    }
}

/// A silent Part swaps its send and starts a note in one block: its old
/// send's ease is up again under the note, so the effect it fed waits for
/// its room as a woken one does (the third review's t1).
#[test]
fn a_send_swapped_under_its_first_note_waits_for_room() {
    let swap = |rig: &mut InstRig| {
        open_send(rig, 3, Fx::Delay, 0.0);
        open_send(rig, 3, Fx::Reverb, 0.5);
        rig.note_on(3, 60);
    };
    let play = |hz| {
        let mut rig = rested(hz);
        open_send(&mut rig, 3, Fx::Delay, 0.5);
        rig.render(12);
        for note in [48, 52, 55, 59] {
            rig.note_on(0, note);
        }
        rig.render(8);
        rig
    };
    // Room for the note beside the reverb, none for the delay with it.
    let mut filled = play(CPU_HZ_REV_V);
    swap(&mut filled);
    let both = filled.inst.bus_cost().0;
    assert_eq!(
        both,
        bus_cost(FxSet::EMPTY.with(Fx::Reverb)).0,
        "the note's bus"
    );
    let mut rig = play(hz_for(booked(&filled)));
    let before = sounding(&rig);
    swap(&mut rig);
    let mut waited = 0;
    loop {
        rig.render(1);
        if rig.inst.held_sends().is_empty() {
            break;
        }
        assert_eq!(rig.fx.resting(), FxSet::ALL, "ran while held");
        waited += 1;
        assert!(waited < 8, "never opened");
    }
    assert!(waited > 0, "ran over the budget");
    assert!(booked(&rig) <= budget(&rig), "over the budget awake");
    assert!(before > 0, "nothing sounded");
}

/// Each effect woken alone and all at once, the pool full: its send stays
/// shut, its state at rest, till what sounds fits its bill; then it opens.
#[test]
fn a_wake_with_the_pool_full_waits_for_its_room() {
    let one = |fx| FxSet::EMPTY.with(fx);
    for woken in [one(Fx::Chorus), one(Fx::Delay), one(Fx::Reverb), FxSet::ALL] {
        // No slack: a budget the chord fills to the cycle.
        let mut rig = full();
        let before = sounding(&rig);
        for fx in Fx::ALL {
            if woken.contains(fx) {
                rig.shared.parts[0].params.out.sends[fx as usize] = SendLevel::new(1.0);
            }
        }
        let mut waited = 0;
        loop {
            rig.render(1);
            assert_eq!(rig.inst.bus_cost(), bus_cost(woken));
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

/// Sends, settings, TYPEs and notes at random, sends closed within a few
/// blocks of opening: no block runs an effect the bus didn't bill, the
/// block one first runs has room for it, and what sounds is within the
/// budget whenever nothing fades and no knob glides.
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
    let (mut slept, mut held, mut closed_held, mut settled) = ([0; 3], 0, 0, 0);
    let mut before = rig.fx.resting();
    let mut reverb = rig.shared.fx.reverb.kind;
    for block in 0..48_000 {
        // Long quiet stretches, so every effect rests and wakes again.
        let quiet = block % 8_000 > 3_200;
        if rig.inst.held_sends().is_empty() {
            if next(90) == 0 {
                let part = &mut rig.shared.parts[next(2) as usize];
                let send = &mut part.params.out.sends[next(3) as usize];
                let shut = quiet || send.get() > 0.0;
                *send = SendLevel::new(if shut { 0.0 } else { 0.6 });
            }
        } else if next(2) == 0 {
            closed_held += 1;
            for part in &mut rig.shared.parts {
                part.params.out.sends = [SendLevel::OFF; 3];
            }
        }
        if quiet {
            for part in &mut rig.shared.parts {
                part.params.out.sends = [SendLevel::OFF; 3];
            }
        }
        if next(60) == 0 {
            let fx = &mut rig.shared.fx;
            fx.delay.rev_send = SendLevel::new(if next(2) == 0 { 0.0 } else { 0.5 });
            fx.chorus.mix = next(100) as f32 / 100.0;
            fx.chorus.mode = next(6) as u8;
            fx.delay.time_ms = 20.0 + next(400) as f32;
            // A SIZE move restarts a ringing ring's count toward rest.
            if !quiet || rig.fx.resting().contains(Fx::Reverb) {
                rig.shared.fx.reverb.size = next(100) as f32 / 100.0;
            }
        }
        if next(400) == 0 {
            let fx = &mut rig.shared.fx;
            let grain = !quiet && next(3) == 0;
            let kind = [DelayType::Tape, DelayType::Grain][usize::from(grain)];
            fx.delay = fx.delay.with(DelayParams::TYPE, kind.value());
            fx.reverb.kind =
                [ReverbType::Quad, ReverbType::Hall][usize::from(!quiet && next(4) == 0)];
            fx.reverb.duck = if !quiet && next(4) == 0 { 0.5 } else { 0.0 };
        }
        // Once quiet, what rests may rest.
        if quiet && block % 8_000 == 3_300 {
            let fx = &mut rig.shared.fx;
            fx.delay = fx.delay.with(DelayParams::TYPE, DelayType::Tape.value());
            (fx.reverb.kind, fx.reverb.duck) = (ReverbType::Quad, 0.0);
        }
        if next(4) == 0 {
            let (ch, note) = (next(2) as u8, 40 + next(40) as u8);
            if quiet || next(8) == 0 {
                rig.note_off(ch, note);
            } else {
                rig.note_on(ch, note);
            }
        }
        rig.render(1);
        let resting = rig.fx.resting();
        let ran = FxSet::ALL.without(resting);
        assert!(
            rig.inst.bus_cost() >= bus_cost(ran),
            "block {block}: {ran:?} ran, {:?} billed",
            rig.inst.bus_cost()
        );
        let slots = rig.inst.allocator().slots();
        let glides: u32 = slots.iter().map(|slot| slot.glide().0).sum();
        let sounds = booked(&rig) - glides;
        // A reverb TYPE runs its extra 19 blocks after its set, shed by then.
        let switched = rig.shared.fx.reverb.kind != reverb;
        reverb = rig.shared.fx.reverb.kind;
        if !before.without(resting).is_empty() && !switched {
            assert!(
                sounds <= budget(&rig),
                "block {block}: {:?} woke over the budget, {sounds}",
                before.without(resting)
            );
        }
        before = resting;
        if !slots.iter().any(|slot| slot.dying()) && glides == 0 {
            settled += 1;
            assert!(sounds <= budget(&rig), "block {block}: {sounds} settled");
        }
        held += usize::from(!rig.inst.held_sends().is_empty());
        for (blocks, fx) in slept.iter_mut().zip(Fx::ALL) {
            *blocks += usize::from(!ran.contains(fx));
        }
    }
    assert!(
        slept.iter().all(|&blocks| blocks > 1_000) && held > 20 && closed_held > 5,
        "slept {slept:?}, held {held}, closed held {closed_held}"
    );
    assert!(settled > 1_000, "settled {settled} blocks");
}
