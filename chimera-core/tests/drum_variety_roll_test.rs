// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! RANDOMIZE on DRUM (ADR 0372): a PAD roll touches its pad alone, a KIT
//! roll is the twelve PAD rolls, every roll keeps a pad's machine, tuning,
//! level, pan, choke, retrig and VARIETY, a NONE pad stays NONE, and the
//! same seed, amounts and base always roll the same kit. Every roll starts
//! from the base, so every amount back at OFF restores it.

use chimera_core::dsp::drum::types::{Kit, Knob, KnobValue, Machine, PadId, PadMachine, Variety};
use chimera_core::project::PartId;
use chimera_core::randomize::kern::roll_kit;
use chimera_core::randomize::{Amount, KitBase, Randomize, Seed, Target};
use chimera_midi::value::U7;

fn rolls(amount: u8, seed: u8, target: Target) -> Randomize {
    let each = Amount::new(amount);
    Randomize {
        osc: each,
        env: each,
        tone: each,
        mods: each,
        seed: Seed::new(seed),
        target,
    }
}

/// DRUM INIT with pad 12 NONE and pad 2 at VARIETY 50.
fn base() -> Kit {
    let mut kit = Kit::DEFAULT;
    kit.pad_mut(PadId::ALL[11]).set_machine(PadMachine::None);
    kit.pad_mut(PadId::ALL[1])
        .set_variety(Variety::new(U7::new(50).unwrap()));
    kit
}

fn rolled(by: &Randomize, selected: PadId) -> Kit {
    let from = base();
    let mut kit = from;
    roll_kit(&mut kit, &from, selected, by);
    kit
}

#[test]
fn a_pad_roll_touches_its_pad_alone() {
    for amount in 1..=3 {
        for seed in [0, 17, 255] {
            let pad = PadId::ALL[3];
            let kit = rolled(&rolls(amount, seed, Target::Pad), pad);
            assert_ne!(kit.pad(pad), base().pad(pad), "amount {amount} seed {seed}");
            for other in PadId::ALL.into_iter().filter(|&each| each != pad) {
                assert_eq!(kit.pad(other), base().pad(other));
            }
        }
    }
}

#[test]
fn a_kit_roll_is_the_twelve_pad_rolls() {
    for seed in [1, 17, 99] {
        let kit = rolled(&rolls(2, seed, Target::Kit), PadId::ALL[0]);
        for each in PadId::ALL {
            let one = rolled(&rolls(2, seed, Target::Pad), each);
            assert_eq!(
                kit.pad(each),
                one.pad(each),
                "seed {seed} pad {}",
                each.index() + 1
            );
        }
        assert_eq!(kit, rolled(&rolls(2, seed, Target::Kit), PadId::ALL[5]));
    }
}

#[test]
fn a_roll_keeps_what_plays_the_pad_and_its_tuning() {
    for seed in 0..=255u8 {
        let kit = rolled(&rolls(3, seed, Target::Kit), PadId::ALL[0]);
        let from = base();
        assert_eq!(kit.tonal(), from.tonal());
        assert_eq!(kit.variety(), from.variety());
        for each in PadId::ALL {
            let (got, was) = (kit.pad(each), from.pad(each));
            assert_eq!(got.machine(), was.machine());
            assert_eq!(
                (
                    got.level(),
                    got.pan(),
                    got.choke(),
                    got.retrig(),
                    got.variety()
                ),
                (
                    was.level(),
                    was.pan(),
                    was.choke(),
                    was.retrig(),
                    was.variety()
                )
            );
            assert_eq!(got.sound().amp().mode(), was.sound().amp().mode());
            assert_eq!(got.sound().amp().vel(), was.sound().amp().vel());
            assert_eq!(got.sound().filter().kind(), was.sound().filter().kind());
            let PadMachine::Machine(machine) = was.machine() else {
                assert_eq!(got, was, "a NONE pad rolled");
                continue;
            };
            // Tuning and what bills: never rolled.
            let kept: &[Knob] = match machine {
                Machine::ToneSnare => &[Knob::A, Knob::C, Knob::G],
                Machine::ToneCowbell => &[Knob::A, Knob::C, Knob::H],
                Machine::ToneCymbal => &[Knob::A, Knob::H],
                Machine::PlainImpulse => &[Knob::A, Knob::C, Knob::D, Knob::G],
                Machine::ToneClap => &[Knob::C],
                Machine::BodyShaker | Machine::PlainNoise => &[],
                Machine::ToneKick
                | Machine::ToneTom
                | Machine::MetalHat
                | Machine::MetalJingle
                | Machine::PlainSine => &[Knob::A],
            };
            for &kn in kept {
                assert_eq!(
                    got.knobs().get(kn),
                    was.knobs().get(kn),
                    "{machine:?} {kn:?}"
                );
            }
        }
    }
}

#[test]
fn the_same_seed_rolls_the_same_kit() {
    let by = rolls(2, 42, Target::Kit);
    assert_eq!(rolled(&by, PadId::ALL[0]), rolled(&by, PadId::ALL[0]));
    assert_ne!(
        rolled(&by, PadId::ALL[0]),
        rolled(&rolls(2, 43, Target::Kit), PadId::ALL[0])
    );
}

#[test]
fn every_amount_off_restores_the_base() {
    let from = base();
    let mut kit = rolled(&rolls(3, 9, Target::Kit), PadId::ALL[0]);
    roll_kit(&mut kit, &from, PadId::ALL[0], &rolls(0, 9, Target::Kit));
    assert_eq!(kit, from);
}

/// The base holds while the kit is still its last roll, and a new one
/// starts after any other edit or on another Part.
#[test]
fn the_base_holds_until_the_kit_is_edited() {
    let (p1, p2) = (PartId::ALL[0], PartId::ALL[1]);
    let mut held = None;
    let first = base();
    let held_base = KitBase::take(&mut held, p1, 10, &first);
    assert_eq!(*held_base.kit(), first);
    held_base.rolled(11);
    // The rolled kit at revision 11: still the same base.
    let mut later = first;
    later
        .pad_mut(PadId::ALL[0])
        .knobs_mut()
        .set(Knob::B, KnobValue::new(U7::new(3).unwrap()));
    assert_eq!(*KitBase::take(&mut held, p1, 11, &later).kit(), first);
    // Edited since (revision 12): the kit as it is.
    assert_eq!(*KitBase::take(&mut held, p1, 12, &later).kit(), later);
    // Another Part: its own.
    assert_eq!(*KitBase::take(&mut held, p2, 12, &first).kit(), first);
}
