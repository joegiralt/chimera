// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM behind bank 2's door (`--features bank2,test-support`): closed, a
//! note is silent and its tones end at once; open, it plays and sounds
//! until its release is out. The door is a process-wide static, so the
//! tests take turns.
#![cfg(all(feature = "bank2", feature = "test-support"))]

use core::mem::MaybeUninit;
use std::sync::Mutex;

use chimera_engine::bank2::DOOR_CELL;
use chimera_engine::dsp::prism::engine::PrismEngine;
use chimera_engine::hw::BLOCK_SIZE;
use chimera_engine::params::{EngineType, ParamSnapshot};

static DOOR: Mutex<()> = Mutex::new(());

fn block(engine: &mut PrismEngine, params: &ParamSnapshot) -> [f32; BLOCK_SIZE] {
    let mut out = [1.0; BLOCK_SIZE];
    engine.render(&mut out, params);
    out
}

fn peak(out: &[f32]) -> f32 {
    out.iter().fold(0.0f32, |most, x| most.max(x.abs()))
}

#[test]
fn closed_door_is_silent() {
    let _door = DOOR.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let params = ParamSnapshot::for_engine(EngineType::Prism);
    let mut slot = MaybeUninit::uninit();
    let engine = PrismEngine::init_in_place(&mut slot);
    // Struck open, then closed under it (an install's erase): it ends.
    DOOR_CELL.open_host();
    engine.note_on(60, 1.0, &params);
    assert!(engine.is_active(), "struck open, it sounds");
    DOOR_CELL.close();
    assert_eq!(block(engine, &params), [0.0; BLOCK_SIZE], "closed, silence");
    assert!(!engine.is_active(), "a closed door ends the note");
    // Struck closed: nothing starts.
    engine.note_on(60, 1.0, &params);
    assert!(!engine.is_active(), "struck closed, nothing starts");
    assert_eq!(
        block(engine, &params),
        [0.0; BLOCK_SIZE],
        "struck closed, silence"
    );
    DOOR_CELL.open_host();
}

#[test]
fn open_door_plays_a_note() {
    let _door = DOOR.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    DOOR_CELL.open_host();
    // Neutral PRISM: tone A a SAW over the keyboard, released over 0.3 s.
    let params = ParamSnapshot::for_engine(EngineType::Prism);
    let mut slot = MaybeUninit::uninit();
    let engine = PrismEngine::init_in_place(&mut slot);
    engine.note_on(60, 1.0, &params);
    let loudest = (0..8)
        .map(|_| peak(&block(engine, &params)))
        .fold(0.0f32, f32::max);
    assert!(loudest > 0.1, "a SAW sounds: peak {loudest}");
    assert!(engine.is_active(), "held, it sounds");
    engine.note_off();
    // 0.3 s of release and a block over.
    for _ in 0..400 {
        let out = block(engine, &params);
        assert!(
            out.iter().all(|x| x.is_finite()),
            "the release stays finite"
        );
    }
    assert!(!engine.is_active(), "the release ends the note");
}
/// A four-note chord of a RING loop tone builds one period a block
/// (`kern::BUILDS_PER_BLOCK`): a note's loop is silent until its build,
/// and the last note sounds by its fourth block.
#[test]
fn a_chord_builds_one_loop_a_block() {
    use chimera_engine::dsp::prism::params::Wave;
    let _door = DOOR.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    DOOR_CELL.open_host();
    let mut params = ParamSnapshot::for_engine(EngineType::Prism);
    params.prism_mut().unwrap().tones[0].wave = Wave::from_code(16).unwrap();
    let mut slots: Vec<MaybeUninit<PrismEngine>> = (0..4).map(|_| MaybeUninit::uninit()).collect();
    let mut chord: Vec<&mut PrismEngine> =
        slots.iter_mut().map(PrismEngine::init_in_place).collect();
    for (engine, note) in chord.iter_mut().zip([60, 64, 67, 71]) {
        engine.note_on(note, 1.0, &params);
    }
    for blocks in 1..=4 {
        let sounding = chord
            .iter_mut()
            .map(|engine| peak(&block(engine, &params)))
            .filter(|&loudest| loudest > 0.0)
            .count();
        assert_eq!(sounding, blocks, "block {blocks}");
    }
}

/// Host time of a voice of each PRISM shape against ALGO INIT's, for the
/// bill's first consts (`budget::PRISM_BASE`, `TONE_COST`, `STRIKE_COST`):
/// `--release -- --ignored --nocapture`.
#[test]
#[ignore]
fn prism_host_timing() {
    use chimera_engine::dsp::fx_bus::FxBus;
    use chimera_engine::dsp::prism::params::{ToneParams, Wave};
    use chimera_engine::dsp::prism::svf::FilterMode;
    use chimera_engine::dsp::voice::Voice;
    use chimera_engine::hw::SampleBudget;
    use chimera_engine::instrument::{AudioShared, DacBlocks, Instrument};
    use chimera_engine::modulation::ModState;
    use chimera_engine::note_queue::{NoteEvent, NoteKind};
    use chimera_engine::preset::Sound;
    use chimera_engine::scope::{ScopeWriter, scope_buffer};
    use chimera_engine::{MidiChannel, MidiNote, Velocity};
    use chimera_hal::SAMPLE_RATE;

    let _door = DOOR.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    DOOR_CELL.open_host();
    const VOICES: u8 = 8;
    const BLOCKS: u32 = 3_000;
    let time = |sound: Option<&ParamSnapshot>| -> f64 {
        let mut shared = Box::<AudioShared>::default();
        if let Some(sound) = sound {
            *shared.parts[0].params = sound.clone();
        }
        let mut inst = Box::new(Instrument::new(
            SAMPLE_RATE,
            SampleBudget::for_cpu(u32::MAX),
        ));
        let (mut fx, mut dac) = (Box::new(FxBus::new()), Box::new(DacBlocks::new()));
        let (writer, _) = Box::leak(Box::new(scope_buffer())).split();
        let mut scope = ScopeWriter::new(writer);
        if sound.is_some() {
            for offset in 0..VOICES {
                inst.handle(
                    NoteEvent {
                        channel: MidiChannel::new(0).unwrap(),
                        note: MidiNote::new(48 + offset * 3).unwrap(),
                        kind: NoteKind::On(Velocity::new(100).unwrap()),
                    },
                    &shared,
                );
            }
        }
        // A strike plays out in 113 blocks: time its first 100, each note
        // struck again.
        let started = std::time::Instant::now();
        for _ in 0..BLOCKS {
            inst.render(&mut fx, &mut dac, &shared, &mut scope);
        }
        started.elapsed().as_secs_f64() * 1e9 / f64::from(BLOCKS) / 64.0
    };
    let tone = |code: u8, filter: FilterMode| ToneParams {
        on: true,
        wave: Wave::from_code(code).unwrap(),
        filter,
        cutoff: 2_000.0,
        reso: 30,
        ..ToneParams::DEFAULT
    };
    let prism = |tones: &[ToneParams]| {
        let mut sound = ParamSnapshot::for_engine(EngineType::Prism);
        let prism = sound.prism_mut().unwrap();
        for (slot, tone) in prism.tones.iter_mut().zip(tones) {
            *slot = *tone;
        }
        for slot in prism.tones.iter_mut().skip(tones.len()) {
            slot.on = false;
        }
        sound
    };
    let empty = time(None);
    let algo = Sound::init(EngineType::Algo).params;
    let per_voice = |sound: &ParamSnapshot| (time(Some(sound)) - empty) / f64::from(VOICES);
    let algo_ns = per_voice(&algo);
    let algo_bill = Voice::cost(&algo, &ModState::new()).0;
    let ratio = f64::from(algo_bill) / algo_ns;
    println!(
        "empty {empty:.2} ns/sample; ALGO INIT {algo_ns:.3} ns a voice-sample, bill {algo_bill}: {ratio:.0} cycles/ns"
    );
    let saw_lp = tone(9, FilterMode::Lp);
    let shapes = [
        ("no tone", prism(&[])),
        ("SAW+LP", prism(&[saw_lp])),
        ("RING loop+LP", prism(&[tone(16, FilterMode::Lp)])),
        ("AH loop+LP", prism(&[tone(19, FilterMode::Lp)])),
        ("NOISE+LP", prism(&[tone(25, FilterMode::Lp)])),
        ("4 x SAW+LP", prism(&[saw_lp; 4])),
    ];
    for (name, sound) in &shapes {
        let ns = per_voice(sound);
        let chain = Voice::cost(sound, &ModState::new()).0
            - chimera_engine::dsp::prism::engine::PrismEngine::sound_cost(sound).0;
        println!(
            "{name:>14}: {ns:.3} ns a voice-sample, {:.0} cycles, engine {:.0} over the chain's {chain}",
            ns * ratio,
            ns * ratio - f64::from(chain)
        );
    }
    // A strike's own: its first 100 blocks, struck again each time.
    let glass = prism(&[tone(21, FilterMode::Lp)]);
    let mut strike_ns = 0.0;
    for _ in 0..30 {
        let mut shared = Box::<AudioShared>::default();
        *shared.parts[0].params = glass.clone();
        let mut inst = Box::new(Instrument::new(
            SAMPLE_RATE,
            SampleBudget::for_cpu(u32::MAX),
        ));
        let (mut fx, mut dac) = (Box::new(FxBus::new()), Box::new(DacBlocks::new()));
        let (writer, _) = Box::leak(Box::new(scope_buffer())).split();
        let mut scope = ScopeWriter::new(writer);
        for offset in 0..VOICES {
            inst.handle(
                NoteEvent {
                    channel: MidiChannel::new(0).unwrap(),
                    note: MidiNote::new(48 + offset * 3).unwrap(),
                    kind: NoteKind::On(Velocity::new(100).unwrap()),
                },
                &shared,
            );
        }
        let started = std::time::Instant::now();
        for _ in 0..100 {
            inst.render(&mut fx, &mut dac, &shared, &mut scope);
        }
        strike_ns += started.elapsed().as_secs_f64() * 1e9 / 100.0 / 64.0;
    }
    let strike_ns = (strike_ns / 30.0 - empty) / f64::from(VOICES);
    let chain = Voice::cost(&glass, &ModState::new()).0
        - chimera_engine::dsp::prism::engine::PrismEngine::sound_cost(&glass).0;
    println!(
        "  GLASS strike: {strike_ns:.3} ns a voice-sample, {:.0} cycles, engine {:.0} over the chain's {chain}",
        strike_ns * ratio,
        strike_ns * ratio - f64::from(chain)
    );
}
