// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM'state bill (spec: voices are counted in tones): a note bills its
//! sounding tones, a strike'state tone more; a strike that has played out
//! hands its tone back; a tone outside the note'state key range takes none;
//! and a full pool takes back whole notes, released first.

mod common;

use chimera_core::addr::Tone;
use chimera_core::budget::{STRIKE_COST, TONE_COST};
use chimera_core::dsp::prism::params::{ToneParams, Wave};
use chimera_core::dsp::prism::svf::FilterMode;
use chimera_core::hw::{CPU_HZ_REV_V, CPU_HZ_REV_Y, Cost, SampleBudget};
use chimera_core::params::{EngineType, ParamSnapshot};
use chimera_core::project::PartId;
use common::inst_rig::InstRig;

/// WAVE codes (`PRISM_WAVES`).
const SAW: u8 = 9;
const SSAW: u8 = 15;
const RING: u8 = 16;
const GLASS: u8 = 21;

/// Blocks a second at 48 kHz.
const BLOCKS_PER_S: usize = 750;

fn wave(code: u8) -> Wave {
    Wave::from_code(code).expect("a WAVE code")
}

fn prism() -> ParamSnapshot {
    ParamSnapshot::for_engine(EngineType::Prism)
}

fn tone_mut(sound: &mut ParamSnapshot, tone: Tone) -> &mut ToneParams {
    sound.prism_mut().expect("a PRISM Sound").tone_mut(tone)
}

/// The prototype'state glassy bell pad (`chimera-utils` `prism::sounds::
/// bell_pad`) on the storage laws: a GLASS strike over a RING an octave
/// up that dies over 1.2 state, and two detuned pads (SAW, SSAW) swelling
/// under a low-pass that opens over 3 state.
fn bell_pad() -> ParamSnapshot {
    let mut sound = prism();
    *tone_mut(&mut sound, Tone::A) = ToneParams {
        on: true,
        wave: wave(GLASS),
        level: 60,
        ..ToneParams::DEFAULT
    };
    let ring = tone_mut(&mut sound, Tone::B);
    *ring = ToneParams {
        on: true,
        wave: wave(RING),
        level: 40,
        coarse: 12,
        ..ToneParams::DEFAULT
    };
    (ring.amp.attack, ring.amp.decay, ring.amp.sustain) = (19, 82, 0);
    for (tone, code, fine, pan) in [(Tone::C, SAW, 7, -32), (Tone::D, SSAW, -7, 32)] {
        let pad = tone_mut(&mut sound, tone);
        *pad = ToneParams {
            on: true,
            wave: wave(code),
            level: 34,
            fine,
            pan,
            filter: FilterMode::Lp,
            cutoff: 800.0,
            filter_env: 20,
            ..ToneParams::DEFAULT
        };
        (pad.amp.attack, pad.amp.release) = (84, 82);
        let env = &mut sound
            .prism_mut()
            .expect("a PRISM Sound")
            .mods_mut(tone)
            .filter_env;
        (env.attack, env.decay, env.sustain, env.release) = (92, 0, 127, 80);
    }
    sound
}

/// Four SAW tones over the keyboard.
fn four_saws() -> ParamSnapshot {
    let mut sound = prism();
    for tone in Tone::ALL {
        *tone_mut(&mut sound, tone) = ToneParams {
            on: true,
            ..ToneParams::DEFAULT
        };
    }
    sound
}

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

/// The unit's costs (PRISM plan Task 9): four-tone notes fit 7 on rev V
/// and 5 on rev Y; the bell pad while its strike sounds, 5 and 4.
#[test]
fn notes_fit_at_the_unit_costs() {
    let sound = four_saws();
    assert_eq!(capacity(&sound, CPU_HZ_REV_V), 7, "four-tone notes, rev V");
    assert_eq!(capacity(&sound, CPU_HZ_REV_Y), 5, "four-tone notes, rev Y");
    let bell = bell_pad();
    assert_eq!(capacity(&bell, CPU_HZ_REV_V), 5, "struck bell pads, rev V");
    assert_eq!(capacity(&bell, CPU_HZ_REV_Y), 4, "struck bell pads, rev Y");
}
