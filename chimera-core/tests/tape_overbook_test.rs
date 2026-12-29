// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! private #1158: a streamed note the CPU fits only by crediting a live victim,
//! which the card then puts behind a dying voice's fade instead, never
//! books past the budget: the fit is judged on the voice it books.

// TAPE as bank 1 builds it, as in tape_stream_test (private #811).
#![cfg(not(feature = "bank2"))]

mod common;

use chimera_core::budget::CONTROL_RESERVE;
use chimera_core::dsp::fx_bus::FxBus;
use chimera_core::dsp::tape_engine::{
    Direction, FADE_HOLD, SliceCode, TapeEngineParams, TapeMachine, ratio_max,
};
use chimera_core::hw::{AUDIO_BUDGET_PERCENT, SampleBudget};
use chimera_core::instrument::NoteOrigin;
use chimera_core::mod_path::ModDestRegistry;
use chimera_core::modulation::ModState;
use chimera_core::note_queue::{NoteEvent, NoteKind};
use chimera_core::params::EngineType;
use chimera_core::project::PartId;
use chimera_core::stream::admit::{STREAM_BUDGET_BPS, bill};
use chimera_core::stream::ring::{Rings, ThirdSlots};
use chimera_core::stream::test_card::TestCard;
use chimera_core::stream::units::{Cents, SourceRate};
use chimera_core::{MidiNote, Velocity};
use common::tape::{OneSource, held_plain, sine};
use common::{InstRig, init_params};

const RATE: u16 = 24_000;
const HZ: SourceRate = SourceRate::new(RATE).unwrap();
const FRAMES: u32 = 720_000;
/// `HEAD_MS`, and room for XFADE's 100 ms before the loop.
const HEAD: u32 = 4_800;

/// WALK at FADE HOLD, no TAPE: no wow, so a note bills its pitch alone.
fn walk() -> TapeEngineParams {
    TapeEngineParams {
        machine: TapeMachine::Walk,
        direction: Direction::Forward,
        start: 0.0,
        end: 1.0,
        tape: 0.0,
        age: 0.0,
        drag: FADE_HOLD,
        slice: SliceCode::OFF,
        ..TapeEngineParams::default()
    }
}

fn bill_of(note: u8) -> u32 {
    let ratio = ratio_max(
        &walk(),
        MidiNote::new(note).unwrap(),
        Cents::ZERO,
        Cents::ZERO,
    );
    bill(HZ, ratio).get()
}

/// A streamed source on Part 1, the CPU budget `room` over the FX bus
/// and the control reserve.
fn rig(room: u32) -> (InstRig, OneSource) {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = (Box::new(Rings::new()), Box::new(ThirdSlots::new()));
    let (_, card_side) = rings.sides(&third).unwrap();
    let held = TestCard::new(card_side, &whole, 0).held(&[0], HEAD);
    let source = OneSource::new(&held);
    let total = u64::from(FxBus::COST.0 + CONTROL_RESERVE.0) + u64::from(room);
    let hz = (total * 4_800_000 / u64::from(AUDIO_BUDGET_PERCENT)).min(u64::from(u32::MAX));
    let mut rig = InstRig::with_budget(SampleBudget::for_cpu(hz as u32));
    let part = &mut rig.shared.parts[0];
    *part.params = init_params(EngineType::Tape);
    *part.params.tape_mut().expect("a TAPE Sound") = walk();
    *part.mod_state = ModState::from_registry(&ModDestRegistry::new(), 8);
    part.source = Some(source.id);
    (rig, source)
}

fn on(rig: &mut InstRig, source: &mut OneSource, note: u8) {
    let ev = NoteEvent {
        channel: rig.shared.parts[0].mix.channel,
        note: MidiNote::new(note).unwrap(),
        kind: NoteKind::On(Velocity::DEFAULT),
    };
    rig.inst
        .handle_from_with(ev, &rig.shared, NoteOrigin::Live, &source.view());
}

fn voice_of(rig: &InstRig, note: u8) -> Option<usize> {
    rig.inst.allocator().slots().iter().position(|slot| {
        slot.part() == Some(PartId::ALL[0]) && slot.note().map(MidiNote::get) == Some(note)
    })
}

/// What the CPU has booked (live voices, terms, the fixed reserve), and
/// its budget.
fn booked(rig: &InstRig) -> (u32, u32) {
    let alloc = rig.inst.allocator();
    let live: u32 = alloc
        .slots()
        .iter()
        .filter(|slot| !slot.dying())
        .map(|slot| slot.cost().0)
        .sum();
    let fixed = FxBus::COST.0 + CONTROL_RESERVE.0 + rig.inst.part_terms_now().0;
    (fixed + live, alloc.budget().as_cost().0)
}

/// Notes 50 to 56, 50's voice stolen (dying, still billed on the card),
/// then 57 on the free ring: eight rings billed, seven voices live.
fn fill(room: u32) -> (InstRig, OneSource, usize) {
    let (mut rig, mut source) = rig(room);
    for note in 50..57 {
        on(&mut rig, &mut source, note);
    }
    let dying = voice_of(&rig, 50).unwrap();
    rig.inst.steal_for_test(dying);
    on(&mut rig, &mut source, 57);
    (rig, source, dying)
}

#[test]
fn a_note_behind_a_fade_is_judged_on_the_voice_it_books() {
    // Measured with the CPU unbounded: what the seven live voices book.
    let (probe, _, _) = fill(u32::MAX / 2);
    let (full, _) = booked(&probe);
    let voice = probe
        .inst
        .allocator()
        .slots()
        .iter()
        .filter(|slot| !slot.is_free() && !slot.dying())
        .map(|slot| slot.cost().0)
        .min()
        .unwrap();
    // Half a voice of slack: a note fits only by crediting a victim.
    let room = full - FxBus::COST.0 - CONTROL_RESERVE.0 + voice / 2;
    let (mut rig, mut source, dying) = fill(room);
    assert!(voice_of(&rig, 57).is_some(), "eight rings sounding");
    let (before, budget) = booked(&rig);
    assert!(before <= budget && before + voice > budget, "CPU full");
    // The card: full on every ring but the dying one's, which takes it.
    let bills = rig.inst.stream_bills();
    let used: u32 = bills.iter().flatten().map(|b| b.get()).sum();
    let behind = bills[dying].unwrap().get();
    let cap = STREAM_BUDGET_BPS.get();
    let note = (58..110)
        .find(|&note| {
            let new = bill_of(note);
            used + new > cap && used - behind + new.max(behind) <= cap
        })
        .expect("a note only the dying ring takes");
    let refused = rig.inst.allocator().refused();
    on(&mut rig, &mut source, note);
    let (after, _) = booked(&rig);
    assert!(after <= budget, "booked {after} over {budget}");
    if rig.inst.allocator().refused() == refused {
        assert!(voice_of(&rig, note).is_some(), "admitted and booked");
    }
}
