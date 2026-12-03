// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The unsafe DSP paths, a few blocks each, short enough for Miri
//! (`just miri`): the ALGO kernel's rows written before read, each
//! engine's in-place build, the reverb's zero-byte build, scratch and
//! unchecked line indices on every TYPE. Under Miri a row or field read
//! before its write, or an index past its line, fails here; natively it
//! only plays.

use core::mem::MaybeUninit;
use std::sync::Mutex;

use chimera_engine::dsp::Stereo;
use chimera_engine::dsp::fx_bus::FxBus;
use chimera_engine::dsp::rev::Reverb;
use chimera_engine::dsp::rev::sync::Tempo;
use chimera_engine::dsp::reverb::{ReverbParams, ReverbType};
use chimera_engine::factory::{FACTORY_LEN, factory_sound};
use chimera_engine::hw::{CPU_HZ_REV_V, SampleBudget};
use chimera_engine::instrument::{AudioShared, DacBlocks, Instrument};
use chimera_engine::note_queue::{NoteEvent, NoteKind};
use chimera_engine::params::EngineType;
use chimera_engine::preset::Sound;
use chimera_engine::scope::{ScopeWriter, scope_buffer};
use chimera_engine::{MidiChannel, MidiNote, Velocity};
use chimera_hal::{BLOCK_SIZE, SAMPLE_RATE};

/// Blocks a chord sounds, then rings after its note-off.
const HELD: usize = if cfg!(miri) { 3 } else { 40 };
const TAIL: usize = if cfg!(miri) { 2 } else { 40 };
/// Blocks each reverb TYPE runs: its switch's fades (15 + 4 + 15) and on.
const PER_TYPE: usize = if cfg!(miri) { 40 } else { 200 };

fn noise(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
}

/// The tests' one scope: its leaked buffer stays reachable from here, so
/// the test is leak-clean even without `-Zmiri-ignore-leaks`.
static SCOPE: Mutex<Option<ScopeWriter>> = Mutex::new(None);

/// A chord of `sound`, held and let go; whether anything sounded.
fn play(sound: &Sound) -> bool {
    let mut shared = Box::<AudioShared>::default();
    *shared.parts[0].params = sound.params.clone();
    *shared.parts[0].mod_state = sound.mod_state.clone();
    let mut inst = Box::new(Instrument::new(
        SAMPLE_RATE,
        SampleBudget::for_cpu(CPU_HZ_REV_V),
    ));
    let (mut fx, mut dac) = (Box::new(FxBus::new()), Box::new(DacBlocks::new()));
    let mut scope = SCOPE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let scope = scope
        .get_or_insert_with(|| ScopeWriter::new(Box::leak(Box::new(scope_buffer())).split().0));
    let ev = |key: u8, kind| NoteEvent {
        channel: MidiChannel::new(0).unwrap(),
        note: MidiNote::new(key).unwrap(),
        kind,
    };
    let notes = [36u8, 55, 64, 79];
    let mut heard = false;
    for block in 0..HELD + TAIL {
        for key in notes {
            if block == 0 {
                inst.handle(ev(key, NoteKind::On(Velocity::new(100).unwrap())), &shared);
            } else if block == HELD {
                inst.handle(ev(key, NoteKind::Off), &shared);
            }
        }
        inst.render(&mut fx, &mut dac, &shared, scope);
        heard |= inst.part_bus(0).iter().any(|&sample| sample != 0.0);
    }
    heard
}

#[test]
fn every_engine_and_factory_sound_plays() {
    let sounds = EngineType::PLAYABLE
        .into_iter()
        .map(Sound::init)
        .chain((0..FACTORY_LEN).filter_map(factory_sound));
    for (index, sound) in sounds.enumerate() {
        let engine = sound.params.engine();
        // TAPE plays no source here, and DRUM no kit (its kernels' own
        // tests strike them): both render, silent.
        let quiet = matches!(engine, EngineType::Tape | EngineType::Drum);
        assert!(play(&sound) || quiet, "sound {index} ({engine:?}) silent");
    }
}

#[test]
fn every_reverb_type_runs_from_its_zero_byte_build() {
    // Not prefilled: under Miri a field `init_in_place` leaves unwritten
    // is uninitialised, and its first read fails.
    let mut slot = Box::new(MaybeUninit::<Reverb>::uninit());
    Reverb::init_in_place(&mut slot);
    // SAFETY: `init_in_place` built a valid reverb in the box.
    let mut reverb = unsafe { Box::from_raw(Box::into_raw(slot).cast::<Reverb>()) };
    let mut seed = 3;
    let mut heard = [false; ReverbType::ALL.len()];
    for (at, &kind) in ReverbType::ALL.iter().enumerate() {
        let params = ReverbParams {
            kind,
            smear: 0.5,
            mix: 0.7,
            ..ReverbParams::DEFAULT
        };
        for _ in 0..PER_TYPE {
            let send: [f32; BLOCK_SIZE] = core::array::from_fn(|_| noise(&mut seed));
            let mut out = Stereo::SILENT;
            reverb.process(
                &send,
                &params,
                params.mix,
                Tempo::DEFAULT,
                SAMPLE_RATE,
                &mut out,
            );
            // Only once the switch has handed over: the previous TYPE's
            // fade-out never counts as this one's sound.
            heard[at] |=
                reverb.running() == kind && out.l.iter().chain(&out.r).any(|&sample| sample != 0.0);
        }
        assert_eq!(reverb.running(), kind);
    }
    assert!(heard.iter().all(|&each| each), "{heard:?}");
}
