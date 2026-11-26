// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A Part's entry under a full budget (ADR 0343): its first note makes room
//! for its fixed overhead (`AdmitDoor::make_room`) only by voices that are
//! billed until they free, never more than two of them, the oldest first,
//! and never fades one for a note it then refuses; a Part whose last voice
//! was stolen keeps its overhead reserved while that voice fades.

mod common;

use chimera_core::budget::{CONTROL_RESERVE, PART_REST};
use chimera_core::dsp::fx_bus::FxBus;
use chimera_core::dsp::knobs::Knobs;
use chimera_core::dsp::voice::Voice;
use chimera_core::hw::{AUDIO_BUDGET_PERCENT, MAX_VOICES, SampleBudget};
use chimera_core::part::PartMode;
use chimera_core::project::PartId;
use common::InstRig;

/// A rig whose budget is `room` cycles a sample beside the bus and the
/// control reserve.
fn rig_with_room(room: u32) -> InstRig {
    let total = u64::from(FxBus::COST.0 + CONTROL_RESERVE.0 + room);
    let hz = total * 4_800_000 / u64::from(AUDIO_BUDGET_PERCENT);
    InstRig::with_budget(SampleBudget::for_cpu(hz as u32))
}

/// INIT ALGO's voice, as every Part of a fresh rig plays it.
fn init_voice(rig: &InstRig) -> u32 {
    let part = &rig.shared.parts[0];
    Voice::cost(&part.params, &part.mod_state).0
}

/// Notes of Part `part` booked and not fading.
fn live_notes(rig: &InstRig, part: usize) -> Vec<u8> {
    let mut notes: Vec<u8> = rig
        .inst
        .allocator()
        .slots()
        .iter()
        .filter(|slot| slot.part() == Some(PartId::ALL[part]) && !slot.dying())
        .filter_map(|slot| slot.note().map(|note| note.get()))
        .collect();
    notes.sort();
    notes
}

fn active_voices(rig: &InstRig) -> usize {
    rig.inst.active().iter().filter(|&&on| on).count()
}

/// Part 1 holds eight INIT ALGO notes with 100 to spare: Part 2's first
/// note fits one stolen voice but for its overhead, two with it. It takes
/// Part 1's two oldest, waits out their fades, and nothing sounds beside
/// them before it starts.
#[test]
fn a_parts_first_note_waits_out_both_victims() {
    let probe = rig_with_room(0);
    let voice = init_voice(&probe);
    let mut rig = rig_with_room(PART_REST.0 + 8 * voice + Knobs::COST.0 + 100);
    for note in 60..68 {
        rig.note_on(0, note);
    }
    rig.render(4);
    assert_eq!(live_notes(&rig, 0), (60..68).collect::<Vec<u8>>());
    let refused = rig.inst.allocator().refused();
    rig.note_on(1, 72);
    assert_eq!(rig.inst.allocator().refused(), refused, "admitted");
    assert_eq!(
        live_notes(&rig, 0),
        (62..68).collect::<Vec<u8>>(),
        "the two oldest, and only two"
    );
    let mut heard = false;
    for _ in 0..6 {
        rig.render(1);
        assert!(active_voices(&rig) <= 8, "no voice beside the two fades");
        heard |= live_notes(&rig, 1) == [72]
            && rig.inst.sounding_parts().contains(&Some(PartId::ALL[1]));
    }
    assert!(heard, "Part 2's note sounds once the fades end");
    assert!(active_voices(&rig) < MAX_VOICES);
}

/// Part 1's one poly voice is the only one Part 2's note may take, the
/// rest MONO: two victims can't be had, so nothing fades and the note is
/// refused.
#[test]
fn no_voice_fades_for_a_note_that_is_then_refused() {
    let probe = rig_with_room(0);
    let voice = init_voice(&probe);
    let sounding = [0usize, 2, 3, 4, 5];
    let mut rig = rig_with_room(5 * (PART_REST.0 + voice + Knobs::COST.0) + 100);
    for &part in &sounding[1..] {
        rig.shared.parts[part].mix.set_mode(PartMode::Mono);
    }
    for &part in &sounding {
        rig.note_on(part as u8, 60 + part as u8);
    }
    rig.render(4);
    let refused = rig.inst.allocator().refused();
    rig.note_on(1, 72);
    assert_eq!(rig.inst.allocator().refused(), refused + 1, "refused");
    assert!(
        rig.inst
            .allocator()
            .slots()
            .iter()
            .all(|slot| !slot.dying()),
        "nothing faded for it"
    );
    assert_eq!(live_notes(&rig, 0), [60]);
}

/// Part 2's note steals Part 1's only voice: until that voice has faded
/// out, both Parts' overheads stay reserved.
#[test]
fn a_part_whose_last_voice_is_stolen_stays_billed_while_it_fades() {
    let probe = rig_with_room(0);
    let voice = init_voice(&probe);
    let mut rig = rig_with_room(2 * (PART_REST.0 + Knobs::COST.0) + voice + 100);
    rig.note_on(0, 60);
    rig.render(4);
    let terms = PART_REST + Knobs::COST;
    assert_eq!(rig.inst.part_terms_now(), terms);
    rig.note_on(1, 72);
    assert_eq!(live_notes(&rig, 1), [72], "stolen");
    assert_eq!(rig.inst.part_terms_now(), terms * 2, "Part 1 still fades");
    rig.render(8);
    assert_eq!(rig.inst.part_terms_now(), terms, "Part 1 gone");
}
