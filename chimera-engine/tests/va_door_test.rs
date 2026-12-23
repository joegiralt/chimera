// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! VA's block through the door (ADR 0414): bank 1's own path on a host and
//! the host's open door (`--features bank2,test-support`) both play what
//! VA played before the move, bit for bit; closed, a VA note is silent and
//! ends. The door is a process-wide static, so the tests take turns.

use std::sync::Mutex;

use chimera_engine::dsp::fx_bus::FxBus;
use chimera_engine::dsp::va::{VaMode, VaParams};
use chimera_engine::hw::{CPU_HZ_REV_V, SampleBudget};
use chimera_engine::instrument::{AudioShared, DacBlocks, Instrument};
use chimera_engine::note_queue::{NoteEvent, NoteKind};
use chimera_engine::params::EngineType;
use chimera_engine::preset::Sound;
use chimera_engine::scope::{ScopeWriter, scope_buffer};
use chimera_engine::{MidiChannel, MidiNote, Velocity};
use chimera_hal::SAMPLE_RATE;

static DOOR: Mutex<()> = Mutex::new(());

/// Part 1's bus, hashed (FNV-1a over the bits), over a chord of `s` held
/// 200 blocks, a re-strike, then 200 of tail, MODE turned to `turn` at
/// block 150 if given (the duck's swap); and the voices sounding after the
/// first block.
fn render(sound: &Sound, turn: Option<VaMode>) -> (u64, usize) {
    let mut shared = Box::<AudioShared>::default();
    *shared.parts[0].params = sound.params.clone();
    *shared.parts[0].mod_state = sound.mod_state.clone();
    let mut inst = Box::new(Instrument::new(
        SAMPLE_RATE,
        SampleBudget::for_cpu(CPU_HZ_REV_V),
    ));
    let (mut fx, mut dac) = (Box::new(FxBus::new()), Box::new(DacBlocks::new()));
    let (writer, _) = Box::leak(Box::new(scope_buffer())).split();
    let mut scope = ScopeWriter::new(writer);
    let ev = |key: u8, kind| NoteEvent {
        channel: MidiChannel::new(0).unwrap(),
        note: MidiNote::new(key).unwrap(),
        kind,
    };
    let notes = [36u8, 55, 64, 79];
    let (mut hash, mut after_one) = (0xcbf2_9ce4_8422_2325u64, 0);
    for block in 0..400 {
        if block == 0 {
            for key in notes {
                inst.handle(ev(key, NoteKind::On(Velocity::new(100).unwrap())), &shared);
            }
        }
        if let Some(mode) = turn.filter(|_| block == 150) {
            shared.parts[0].params.va_mut().expect("a VA Sound").mode = mode;
        }
        if block == 100 {
            inst.handle(
                ev(notes[0], NoteKind::On(Velocity::new(60).unwrap())),
                &shared,
            );
        }
        if block == 200 {
            for key in notes {
                inst.handle(ev(key, NoteKind::Off), &shared);
            }
        }
        inst.render(&mut fx, &mut dac, &shared, &mut scope);
        if block == 0 {
            after_one = inst.sounding();
        }
        for byte in inst
            .part_bus(0)
            .iter()
            .flat_map(|sample| sample.to_bits().to_le_bytes())
        {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    (hash, after_one)
}

/// VA INIT in `mode`, plain or with every knob off its default.
fn va(mode: VaMode, busy: bool) -> Sound {
    let mut sound = Sound::init(EngineType::Va);
    let knobs: &mut VaParams = sound.params.va_mut().expect("a VA Sound");
    knobs.mode = mode;
    if busy {
        (knobs.wave, knobs.shape, knobs.coarse, knobs.fine) =
            ([0.2, 0.8], [0.4, 0.7], [0, 7], [0.0, 9.0]);
        (knobs.amount, knobs.sub, knobs.stability, knobs.noise) = (0.7, 0.5, 0.6, 0.3);
    }
    sound
}

/// Every MODE plain and busy, and MIX turned to each other MODE mid-note.
fn cases() -> Vec<(Sound, Option<VaMode>)> {
    let mut all: Vec<_> = VaMode::ALL
        .iter()
        .flat_map(|&mode| [(va(mode, false), None), (va(mode, true), None)])
        .collect();
    all.extend(
        VaMode::ALL[1..]
            .iter()
            .map(|&mode| (va(VaMode::Mix, true), Some(mode))),
    );
    all
}

/// Taken on prism-firmware before the move (0378d5c3), bank 1's own path.
const BEFORE: &[u64] = &[
    0x8994_be81_983e_8dbf,
    0x79d3_e0a9_e850_c09d,
    0x4691_9ace_0c41_f3b3,
    0xeb40_1946_e12d_d1b0,
    0x6e9c_316e_15d7_0ea2,
    0x9dd8_f7c3_6001_ad06,
    0xf519_850d_bf38_8c9b,
    0x2ef2_2e3a_2298_f5b6,
    0x798c_07ca_0a59_94f9,
    0xd3a6_f1f5_76b1_54a6,
    0x8898_5a16_1bf4_919e,
    0x865a_4c07_1de3_6ddd,
    0xa118_4dfe_a2cc_eb54,
    0x4bb1_1ecb_ba4d_5f24,
    0xcdef_356f_d26b_e4c3,
    0x1a4e_f275_4d83_dad0,
    0x8fd1_2d0d_ac79_3519,
    0x982b_9a6e_d80d_68dc,
    0xf793_3175_1995_cde7,
    0x7f19_e6d3_276c_2cd6,
    0xac60_e9d8_e472_27d5,
    0x6035_3abb_5305_b0aa,
    0x11c0_08a7_7cd3_e726,
    0x2415_16ec_4fbf_ddf0,
    0xac91_93ba_82d7_ed93,
    0xd02e_cbac_c116_384a,
    0x624c_383d_0e0c_6a99,
    0x3335_e140_5210_6243,
    0xe563_1566_9d83_5db9,
    0xf57a_96d0_6c93_1194,
    0xd4d5_a196_bf9d_2c32,
    0xa6c1_393d_c75f_20e9,
];

fn hashes() -> Vec<u64> {
    cases()
        .iter()
        .map(|(sound, turn)| render(sound, *turn).0)
        .collect()
}

#[test]
fn va_plays_as_before_the_move() {
    let _turn = DOOR.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    #[cfg(all(feature = "bank2", feature = "test-support"))]
    chimera_engine::bank2::DOOR_CELL.open_host();
    let got = hashes();
    #[cfg(all(feature = "bank2", feature = "test-support"))]
    chimera_engine::bank2::DOOR_CELL.close();
    assert_eq!(got, BEFORE);
}

#[cfg(all(feature = "bank2", feature = "test-support"))]
#[test]
fn va_with_the_door_closed_is_silent_and_ends() {
    let _turn = DOOR.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    assert!(!chimera_engine::bank2::DOOR_CELL.is_open());
    let silent = {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for _ in 0..400 * chimera_hal::BLOCK_SIZE * 4 {
            // each sample is +0: its bits xor nothing in
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash
    };
    for (sound, turn) in cases() {
        assert_eq!(render(&sound, turn), (silent, 0));
    }
}
