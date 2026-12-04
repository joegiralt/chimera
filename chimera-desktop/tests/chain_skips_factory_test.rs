// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Every factory Sound plays bit for bit with the chain's bit-for-bit
//! skips taken and forced off (ADR 0373, 0375, the fixed columns): a
//! chord, a CUTOFF and RES turn mid-note, the release, a quieter note.

use chimera_core::dsp::fx_bus::FxBus;
use chimera_core::dsp::knobs::KnobPublisher;
use chimera_core::dsp::skips::{self, Skip};
use chimera_core::hw::{CPU_HZ_REV_V, SampleBudget};
use chimera_core::instrument::{AudioShared, DacBlocks, Instrument};
use chimera_core::note_queue::{NoteEvent, NoteKind};
use chimera_core::preset::Sound;
use chimera_core::project::Loads;
use chimera_core::scope::{ScopeWriter, scope_buffer};
use chimera_core::source_table::GateView;
use chimera_core::tracked::Tracked;
use chimera_core::{MidiChannel, MidiNote, Velocity};
use chimera_desktop::factory_sounds::{build, source};
use chimera_hal::SAMPLE_RATE;
use std::path::Path;

/// What happens before which block.
enum Event {
    Chord(&'static [u8], u8),
    Release(&'static [u8]),
    Turn,
}

const CHORD: &[u8] = &[48, 52, 55, 64];
const NOTE: &[u8] = &[60];
const SCRIPT: [(usize, Event); 6] = [
    (4, Event::Chord(CHORD, 100)),
    (150, Event::Turn),
    (300, Event::Release(CHORD)),
    (500, Event::Chord(NOTE, 60)),
    (600, Event::Release(NOTE)),
    (900, Event::Release(&[])),
];

/// `sound` through the `Instrument`, every DAC sample's bits.
fn render(sound: &Sound) -> Vec<u32> {
    let mut sound = Tracked::fresh(sound.clone());
    let loads = Loads::NONE.next();
    let mut publisher = KnobPublisher::new();
    let mut shared = Box::<AudioShared>::default();
    shared.publish_sound(0, &sound, loads, &mut publisher);
    let budget = SampleBudget::for_cpu(CPU_HZ_REV_V);
    let mut inst = Box::new(Instrument::new(SAMPLE_RATE, budget));
    let (mut fx, mut dac) = (Box::new(FxBus::new()), Box::new(DacBlocks::new()));
    let mut scope = ScopeWriter::new(Box::leak(Box::new(scope_buffer())).split().0);
    let none = GateView::empty();
    let event = |note: u8, kind| NoteEvent {
        channel: MidiChannel::clamped(0),
        note: MidiNote::new(note).expect("a MIDI note"),
        kind,
    };
    let mut out = Vec::new();
    for block in 0..SCRIPT[SCRIPT.len() - 1].0 {
        for (_, step) in SCRIPT.iter().filter(|(at, _)| *at == block) {
            match step {
                Event::Chord(notes, velocity) => {
                    let on = NoteKind::On(Velocity::new(*velocity).expect("a velocity"));
                    for &note in *notes {
                        inst.handle_with(event(note, on), &shared, &none);
                    }
                }
                Event::Release(notes) => {
                    for &note in *notes {
                        inst.handle_with(event(note, NoteKind::Off), &shared, &none);
                    }
                }
                Event::Turn => {
                    sound.params.filter.cutoff *= 0.5;
                    sound.params.filter.resonance = 0.4;
                    shared.publish_sound(0, &sound, loads, &mut publisher);
                }
            }
        }
        inst.render_with(&mut fx, &mut dac, &shared, &mut scope, &none);
        out.extend(dac.out().iter().flatten().map(|x| x.to_bits()));
    }
    out
}

#[test]
fn every_factory_sound_plays_the_same_with_the_skips_forced_off() {
    let dir = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tools/factory-sounds"
    ));
    let all = build::sounds(dir, None).expect("the factory Sounds build");
    assert!(all.len() >= 100, "{} factory Sounds", all.len());
    for entry in &all {
        let sound = source::to_sound(entry).expect("a factory Sound decodes");
        skips::force(&[]);
        let taken = render(&sound);
        skips::force(&Skip::BIT_FOR_BIT);
        let forced = render(&sound);
        skips::force(&[]);
        let first = taken.iter().zip(&forced).position(|(a, b)| a != b);
        assert!(
            first.is_none(),
            "{}: the skips moved the sound from value {first:?}",
            entry.name.as_str()
        );
    }
}
