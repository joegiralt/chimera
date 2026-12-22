// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The review of private #1157's admission repros (ADR 0343): an admitted note
//! leaves the booking within the budget, and its next publish sheds nothing.

mod common;

use chimera_core::budget::{CONTROL_RESERVE, PART_REST};
use chimera_core::dsp::fx_bus::FxBus;
use chimera_core::dsp::voice::Voice;
use chimera_core::hw::{AUDIO_BUDGET_PERCENT, SampleBudget};
use chimera_core::project::PartId;
use common::InstRig;

fn rig_with_room(room: u32) -> InstRig {
    let total = u64::from(FxBus::COST.0 + CONTROL_RESERVE.0 + room);
    let hz = total * 4_800_000 / u64::from(AUDIO_BUDGET_PERCENT);
    InstRig::with_budget(SampleBudget::for_cpu(hz as u32))
}

fn booked(rig: &InstRig) -> (u32, u32) {
    let alloc = rig.inst.allocator();
    let live: u32 = alloc
        .slots()
        .iter()
        .filter(|s| !s.dying())
        .map(|s| s.cost().0)
        .sum();
    (
        FxBus::COST.0 + CONTROL_RESERVE.0 + rig.inst.part_terms_now().0 + live,
        alloc.budget().as_cost().0,
    )
}

fn dying(rig: &InstRig) -> usize {
    rig.inst
        .allocator()
        .slots()
        .iter()
        .filter(|s| s.dying())
        .count()
}

/// Part 1 holds three 6-OP-ish voices costlier than Part 2's INIT ALGO
/// note, the budget's slack under PART_REST: Part 2's first note steals one
/// (fits frees the victim's whole bill) but the victim's slot keeps
/// billing its fade, so PART_REST is booked against room not yet freed.
#[test]
fn first_note_stealing_a_costlier_voice_stays_in_budget() {
    let probe = rig_with_room(0);
    let cheap = {
        let part = &probe.shared.parts[1];
        Voice::cost(&part.params, &part.mod_state).0
    };
    // A heavier Part 1: every operator at full level.
    let mut heavy_rig = rig_with_room(0);
    for op in heavy_rig.shared.parts[0]
        .params
        .algo_mut()
        .expect("an ALGO Sound")
        .ops
        .iter_mut()
    {
        op.level = 99;
    }
    let heavy = {
        let part = &heavy_rig.shared.parts[0];
        Voice::cost(&part.params, &part.mod_state).0
    };
    println!("cheap {cheap} heavy {heavy}");
    assert!(heavy > cheap);
    // Room for Part 1's overhead, three heavy voices and its knobs, + 50.
    let mut rig = rig_with_room(PART_REST.0 + 3 * heavy + 6 + 150);
    rig.shared.parts[0].params = heavy_rig.shared.parts[0].params.clone();
    for note in [60, 64, 67] {
        rig.note_on(0, note);
    }
    rig.render(4);
    let (b0, budget) = booked(&rig);
    println!("before: booked {b0} of {budget}, dying {}", dying(&rig));
    assert!(b0 <= budget);
    let refused = rig.inst.allocator().refused();
    rig.note_on(1, 72);
    assert_eq!(rig.inst.allocator().refused(), refused, "admitted");
    let (b1, _) = booked(&rig);
    println!(
        "after note-on: booked {b1} of {budget}, dying {}",
        dying(&rig)
    );
    // A publish lands within the fade: recost runs on the new snapshot.
    let republished: Box<chimera_core::instrument::AudioShared> = Box::new((*rig.shared).clone());
    rig.block(&republished);
    let (b2, _) = booked(&rig);
    println!(
        "after a publish: booked {b2} of {budget}, dying {}",
        dying(&rig)
    );
    let part2: Vec<_> = rig
        .inst
        .allocator()
        .slots()
        .iter()
        .filter(|s| s.part() == Some(PartId::ALL[1]))
        .map(|s| (s.note(), s.dying()))
        .collect();
    println!("part 2 slots {part2:?}");
    assert!(
        b1 <= budget,
        "booked {b1} over {budget} right after admission"
    );
    assert!(b2 <= budget, "booked {b2} over {budget} after a publish");
    // Room for it may shed one of Part 1's (`make_room`), never its own.
    assert_eq!(part2, [(chimera_core::MidiNote::new(72), false)]);
    assert!(dying(&rig) <= 1);
}

/// Part 2's note steals Part 1's oldest RES voice: its terms stay
/// `reserved`'s (never the stolen slot's), and the voice, still RES while
/// it fades, is billed its fade alone, not RES's held extra over Part 2's
/// ALGO too: the next publish sheds nothing.
#[test]
fn stealing_a_res_parts_first_slot_credits_terms_it_still_owes() {
    use chimera_core::dsp::modal::ResonatorMode;
    use chimera_core::params::{EngineType, ParamSnapshot};
    let mut res = ParamSnapshot::for_engine(EngineType::Modal);
    res.modal_mut().expect("a MODAL Sound").mode = ResonatorMode::Modal;
    let res_cost = Voice::cost(&res, &chimera_core::modulation::ModState::new()).0;
    let probe = rig_with_room(0);
    let cheap = {
        let part = &probe.shared.parts[1];
        Voice::cost(&part.params, &part.mod_state).0
    };
    // Part 1: three RES; Part 2: one INIT ALGO already sounding. Slack 60.
    let room = 2 * PART_REST.0 + 3 * res_cost + 6 + 95 + cheap + 6 + 60;
    let mut rig = rig_with_room(room);
    *rig.shared.parts[0].params = res.clone();
    for note in [60, 64, 67] {
        rig.note_on(0, note);
    }
    rig.note_on(1, 80);
    rig.render(4);
    let (b0, budget) = booked(&rig);
    println!(
        "res {res_cost} cheap {cheap}; before: booked {b0} of {budget}, dying {}",
        dying(&rig)
    );
    // Part 2's second note: no free room, steals Part 1's oldest (its terms on it).
    rig.note_on(1, 82);
    let (b1, _) = booked(&rig);
    println!("after note-on: booked {b1}, dying {}", dying(&rig));
    assert!(
        b1 <= budget,
        "booked {b1} over {budget} right after admission"
    );
    for _ in 0..4 {
        let republished: Box<chimera_core::instrument::AudioShared> =
            Box::new((*rig.shared).clone());
        rig.block(&republished);
        let (b2, _) = booked(&rig);
        println!("after a publish: booked {b2}, dying {}", dying(&rig));
        assert!(b2 <= budget, "booked {b2} over {budget} after a publish");
        assert_eq!(dying(&rig), 0, "a voice shed after an admitted steal");
    }
}
