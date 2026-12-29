// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM'state bill (spec: voices are counted in tones): a note bills its
//! sounding tones, a strike'state tone more; a strike that has played out
//! hands its tone back; a tone outside the note'state key range takes none;
//! and a full pool takes back whole notes, released first.

mod common;

use chimera_core::addr::Tone;
use chimera_core::budget::{STRIKE_COST, TONE_COST};
use chimera_core::dsp::prism::params::ToneParams;
use chimera_core::hw::{CPU_HZ_REV_V, CPU_HZ_REV_Y, Cost, SampleBudget};
use chimera_core::params::ParamSnapshot;
use chimera_core::project::PartId;
use common::inst_rig::InstRig;
use common::prism::{BLOCKS_PER_S, bell_pad, four_saws, prism, tone_mut};

fn rig(sound: &ParamSnapshot, budget: SampleBudget) -> InstRig {
    chimera_core::bank2::DOOR_CELL.open_host_if_linked();
    let mut rig = InstRig::with_budget(budget);
    *rig.shared.parts[0].params = sound.clone();
    rig
}

/// Part 1'state slot for `key`, not dying.
fn slot_for(bed: &InstRig, key: u8) -> Option<usize> {
    bed.inst.allocator().slots().iter().position(|state| {
        state.part() == Some(PartId::ALL[0])
            && !state.dying()
            && state.note().map(|note| note.get()) == Some(key)
    })
}

fn booked(bed: &InstRig, key: u8) -> Cost {
    let slot = slot_for(bed, key).expect("a slot for the key");
    bed.inst.allocator().slots()[slot].cost()
}

#[test]
fn bell_bill_drops_when_the_strike_ends() {
    let mut bed = rig(&bell_pad(), SampleBudget::for_cpu(u32::MAX));
    bed.note_on(0, 60);
    bed.render(1);
    let struck = booked(&bed, 60);
    bed.render(BLOCKS_PER_S / 5);
    let rung = booked(&bed, 60);
    assert_eq!(
        struck.0 - rung.0,
        TONE_COST.0 + STRIKE_COST.0,
        "struck {struck:?}, 200 ms on {rung:?}"
    );
    // The ring dies out and hands its tone back too; the pads hold.
    bed.render(2 * BLOCKS_PER_S);
    assert_eq!(
        rung.0 - booked(&bed, 60).0,
        TONE_COST.0,
        "the ring hands its tone back"
    );
}

#[test]
fn out_of_range_tone_costs_nothing() {
    let mut sound = prism();
    for tone in [Tone::A, Tone::B] {
        *tone_mut(&mut sound, tone) = ToneParams {
            on: true,
            ..ToneParams::DEFAULT
        };
    }
    tone_mut(&mut sound, Tone::B).high = 59;
    // Each note a Part'state first voice, so each bills the Part'state knobs alike.
    let bill = |key: u8| {
        let mut bed = rig(&sound, SampleBudget::for_cpu(u32::MAX));
        bed.note_on(0, key);
        // A note waiting to start bills every tone that is on.
        bed.render(2);
        booked(&bed, key)
    };
    assert_eq!(
        bill(60).0 + TONE_COST.0,
        bill(59).0,
        "tone B bills on 59, not on 60"
    );
}

/// Holds notes from 40 up until one takes a held note'state voice; how many
/// fit at `cpu_hz`.
fn capacity(sound: &ParamSnapshot, cpu_hz: u32) -> u8 {
    let mut bed = rig(sound, SampleBudget::for_cpu(cpu_hz));
    for count in 0..32 {
        bed.note_on(0, 40 + count);
        bed.render(1);
        if (40..=40 + count).any(|key| slot_for(&bed, key).is_none()) {
            return count;
        }
    }
    panic!("no note was ever taken back")
}

#[test]
fn chord_steals_whole_notes() {
    let sound = four_saws();
    let fit = capacity(&sound, CPU_HZ_REV_V);
    assert!(fit >= 2, "{fit} four-tone notes fit");
    let mut bed = rig(&sound, SampleBudget::for_cpu(CPU_HZ_REV_V));
    for key in 40..40 + fit {
        bed.note_on(0, key);
        bed.render(1);
    }
    // The second note let go: its tones ring their release.
    bed.note_off(0, 41);
    bed.render(1);
    let next = 40 + fit;
    bed.note_on(0, next);
    bed.render(1);
    assert_eq!(slot_for(&bed, 41), None, "the released note is taken back");
    for key in (40..next).filter(|&key| key != 41) {
        assert!(
            slot_for(&bed, key).is_some(),
            "held note {key} keeps its voice"
        );
    }
    let slots = bed.inst.allocator().slots();
    let dying = slots.iter().filter(|state| state.dying()).count();
    assert!(dying <= 1, "one whole voice, {dying} dying");
}

/// Four-tone notes on rev V: 7 beside the shipping bus, asleep in these
/// rigs; 6 with `master-tape`, whose bus bills whole (`FxBus::COST_TAPE`).
const SAWS_REV_V: u8 = if cfg!(feature = "master-tape") { 6 } else { 7 };

/// The unit's costs (PRISM plan Task 9): four-tone notes fit 7 on rev V
/// and 5 on rev Y; the bell pad while its strike sounds, 5 and 4.
#[test]
fn notes_fit_at_the_unit_costs() {
    let sound = four_saws();
    assert_eq!(
        capacity(&sound, CPU_HZ_REV_V),
        SAWS_REV_V,
        "four-tone notes, rev V"
    );
    assert_eq!(capacity(&sound, CPU_HZ_REV_Y), 5, "four-tone notes, rev Y");
    let bell = bell_pad();
    assert_eq!(capacity(&bell, CPU_HZ_REV_V), 5, "struck bell pads, rev V");
    assert_eq!(capacity(&bell, CPU_HZ_REV_Y), 4, "struck bell pads, rev Y");
}

/// What MAX VOICES' band counts PRISM's pool in (PRISM pictures plan
/// Task 7): the notes the allocator admits beside the reserve the audio
/// publishes, times the tones each sounds.
#[test]
fn tone_pool_matches_what_the_allocator_admits() {
    use chimera_core::dsp::prism::pool::tone_pool;
    use chimera_core::modulation::ModState;
    let mods = ModState::new();
    let mut seen = Vec::new();
    for (name, sound) in [("four saws", four_saws()), ("bell pad", bell_pad())] {
        let tones = sound.prism().tones.iter().filter(|tone| tone.on).count();
        for cpu_hz in [CPU_HZ_REV_V, CPU_HZ_REV_Y] {
            let budget = SampleBudget::for_cpu(cpu_hz);
            let mut one = rig(&sound, budget);
            one.note_on(0, 40);
            one.render(1);
            let reserve = Cost(u32::from(one.inst.reserve()));
            let pool = tone_pool(&sound, &mods, (budget, reserve), 12);
            let notes = usize::from(capacity(&sound, cpu_hz).min(12));
            assert_eq!(usize::from(pool), notes * tones, "{name} at {cpu_hz}");
            seen.push(pool);
            let capped = tone_pool(&sound, &mods, (budget, reserve), 2);
            assert_eq!(usize::from(capped), 2 * tones, "{name}: MAX VOICES caps it");
        }
    }
    // Rev V, rev Y: four SAWs 28 (24 with `master-tape`) and 20, the bell
    // pad 20 and 16.
    assert_eq!(seen, [4 * u16::from(SAWS_REV_V), 20, 20, 16]);
}
