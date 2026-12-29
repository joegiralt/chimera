// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! ALGO's block through the door (ADR 0212): bank 1's own path on a host
//! and the host's open door (`--features bank2,test-support`) both play
//! what ALGO played before the move, bit for bit; closed, an ALGO note is
//! silent and ends. The door is a process-wide static, so the tests take
//! turns.

use std::sync::Mutex;

use chimera_engine::dsp::fx_bus::FxBus;
use chimera_engine::factory::{FACTORY_LEN, factory_sound};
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
/// 200 blocks, a re-strike, then 200 of tail, every LEVEL set to `lift`
/// at block 150 if given; and the voices sounding after the first block.
fn render(s: &Sound, lift: Option<u8>) -> (u64, usize) {
    let mut shared = Box::<AudioShared>::default();
    *shared.parts[0].params = s.params.clone();
    *shared.parts[0].mod_state = s.mod_state.clone();
    let mut inst = Box::new(Instrument::new(
        SAMPLE_RATE,
        SampleBudget::for_cpu(CPU_HZ_REV_V),
    ));
    let (mut fx, mut dac) = (Box::new(FxBus::new()), Box::new(DacBlocks::new()));
    let (w, _) = Box::leak(Box::new(scope_buffer())).split();
    let mut scope = ScopeWriter::new(w);
    let ev = |n: u8, kind| NoteEvent {
        channel: MidiChannel::new(0).unwrap(),
        note: MidiNote::new(n).unwrap(),
        kind,
    };
    let notes = [36u8, 55, 64, 79];
    let (mut h, mut after_one) = (0xcbf2_9ce4_8422_2325u64, 0);
    for b in 0..400 {
        if b == 0 {
            for n in notes {
                inst.handle(ev(n, NoteKind::On(Velocity::new(100).unwrap())), &shared);
            }
        }
        if let Some(level) = lift.filter(|_| b == 150) {
            for op in shared.parts[0]
                .params
                .algo_mut()
                .expect("an ALGO Sound")
                .ops
                .iter_mut()
            {
                op.level = level;
            }
        }
        if b == 100 {
            inst.handle(
                ev(notes[0], NoteKind::On(Velocity::new(60).unwrap())),
                &shared,
            );
        }
        if b == 200 {
            for n in notes {
                inst.handle(ev(n, NoteKind::Off), &shared);
            }
        }
        inst.render(&mut fx, &mut dac, &shared, &mut scope);
        if b == 0 {
            after_one = inst.sounding();
        }
        for byte in inst
            .part_bus(0)
            .iter()
            .flat_map(|v| v.to_bits().to_le_bytes())
        {
            h = (h ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    (h, after_one)
}

/// ALGO INIT and the built-in Sounds that play ALGO.
fn sounds() -> Vec<Sound> {
    let mut v = vec![Sound::init(EngineType::Algo)];
    v.extend(
        (0..FACTORY_LEN)
            .filter_map(factory_sound)
            .filter(|s| s.params.engine() == EngineType::Algo),
    );
    v
}

/// Taken on main before the move (bc20ae7c), bank 1's own path.
const BEFORE: &[u64] = &[
    0x5dbbd9934cb41307,
    0x39cf14bdaf73360d,
    0x69a89a9a526d3aba,
    0x6d942e30bab3d7c1,
    0xf68be0b5a42ed2f1,
    0x16731b03a8558cb9,
    0x53519f387585fa4a,
    0x0066615f9d116c31,
    0x56d87973969cd990,
    0x547570ece616094c,
    0x9b26bd5501773380,
    0x8bf931a905da35af,
    0x215c8502144850ad, // private #164: its ENV 3 → PITCH swoop ramps (ADR 0316)
];

fn hashes() -> Vec<u64> {
    sounds().iter().map(|s| render(s, None).0).collect()
}

#[test]
fn algo_plays_as_before_the_move() {
    let _g = DOOR.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(all(feature = "bank2", feature = "test-support"))]
    chimera_engine::bank2::DOOR_CELL.open_host();
    let h = hashes();
    #[cfg(all(feature = "bank2", feature = "test-support"))]
    chimera_engine::bank2::DOOR_CELL.close();
    // With the master tape's bus (`master-tape`, 1,494) CHOIR's and VOX's
    // four notes no longer fit beside their re-strike's tail since their
    // bills rose to the unit's worst blocks (ADR 0262): their allocation,
    // not their DSP, differs.
    let mut before = BEFORE.to_vec();
    if cfg!(feature = "master-tape") {
        (before[9], before[12]) = (0x5817_f5ef_944f_c7d2, 0x9043_b83d_761b_8ab6);
    }
    assert_eq!(h, before);
}

#[cfg(all(feature = "bank2", feature = "test-support"))]
#[test]
fn algo_with_the_door_closed_is_silent_and_ends() {
    let _g = DOOR.lock().unwrap_or_else(|e| e.into_inner());
    assert!(!chimera_engine::bank2::DOOR_CELL.is_open());
    let silent = {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for _ in 0..400 * chimera_hal::BLOCK_SIZE * 4 {
            // each sample is +0: its bits xor nothing in
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    };
    for s in sounds() {
        assert_eq!(render(&s, None), (silent, 0));
    }
}

/// Operators silent at note-on while their envelopes decay, lit mid-note:
/// a silent op's envelope skips only while it holds (`skip_held`), so a
/// decaying one keeps its steps and is heard where it had got to.
fn decaying() -> Sound {
    let mut s = Sound::init(EngineType::Algo);
    for (i, op) in s
        .params
        .algo_mut()
        .expect("an ALGO Sound")
        .ops
        .iter_mut()
        .enumerate()
    {
        let i = i as u8;
        (op.ar, op.d1r, op.d1l, op.d2r) = (12 + i, 4 + i, 10, 3);
        op.level = if i == 0 { 99 } else { 0 };
    }
    s
}

/// Taken on main before the move (5ec76841), then again for ADR 0375: an
/// idle operator's phase holds, so a lit one starts from where it stopped
/// (its envelope still keeps its steps).
const DECAYING_LIT: u64 = 0xb9f3_87b4_bc1f_e234;

#[test]
fn a_silent_op_lit_mid_decay_keeps_its_steps_from_its_held_phase() {
    let _g = DOOR.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(all(feature = "bank2", feature = "test-support"))]
    chimera_engine::bank2::DOOR_CELL.open_host();
    let h = render(&decaying(), Some(99)).0;
    #[cfg(all(feature = "bank2", feature = "test-support"))]
    chimera_engine::bank2::DOOR_CELL.close();
    assert_eq!(h, DECAYING_LIT, "{h:#018x}");
}
