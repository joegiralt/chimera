// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! VA FM's OSC 1, LOOPFM's render and SOFT SYNC's OSC 2 through the door
//! (ADR 0163): with no door (a build without `bank2`) or open, they play
//! every bit they played in bank 1. NOISE's pass (ADR 0197) likewise, as
//! called directly. Closed, the whole block is bank 2's (ADR 0414): every
//! MODE is silent and the voice ends.

use core::mem::MaybeUninit;

use chimera_engine::dsp::va::{NoiseKind, VaEngine, VaMode, VaParams};
use chimera_engine::project::PartId;
use chimera_hal::BLOCK_SIZE;

const SR: u32 = chimera_hal::SAMPLE_RATE;
const BLOCKS: usize = 200;

/// A door MODE's runs, a sub, STABILITY's jitter, the duck both ways (MIX
/// to `mode` at block 60, back at 140), on a low and a high note; SOFT
/// SYNC's OSC 2 a fifth up.
fn scene(note: u8, b: usize, mode: VaMode) -> VaParams {
    VaParams {
        mode: if (60..140).contains(&b) {
            mode
        } else {
            VaMode::Mix
        },
        wave: [(b % 4) as f32 / 3.0, 2.0 / 3.0],
        shape: [0.3, 0.6],
        amount: if b < 100 { 0.5 } else { 1.0 },
        stability: 0.5,
        sub: 0.5,
        coarse: [
            0,
            if note > 70 || mode == VaMode::SoftSync {
                7
            } else {
                0
            },
        ],
        ..VaParams::default()
    }
}

/// Each block's output, for `params` from a fresh note.
fn take(note: u8, params: impl Fn(usize) -> VaParams) -> Vec<[f32; BLOCK_SIZE]> {
    let mut slot = Box::new(MaybeUninit::<VaEngine>::uninit());
    let e = VaEngine::init_in_place(&mut slot);
    let p = params(0);
    e.hold();
    e.note_on(note, &p, PartId::new(0).unwrap(), SR);
    (0..BLOCKS)
        .map(|b| {
            let mut out = [0.0f32; BLOCK_SIZE];
            e.render(&mut out, &params(b), SR);
            out
        })
        .collect()
}

/// FNV-1a over the blocks' bits.
fn print(blocks: &[[f32; BLOCK_SIZE]]) -> u64 {
    blocks.iter().flatten().fold(0xcbf2_9ce4_8422_2325, |h, v| {
        (h ^ u64::from(v.to_bits())).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The scenes' prints before the move (`896bae53`, OSC 1's MOD render
/// called in place; SOFT SYNC's at `52b48dd7`, OSC 2's reversing render
/// called in place; LOOPFM's re-recorded for its curve, private #683).
const BEFORE: [(VaMode, u8, u64); 6] = [
    (VaMode::Fm, 48, 0x69d1_9009_2f94_a263),
    (VaMode::Fm, 84, 0xe30a_41c6_2610_2b05),
    (VaMode::LoopFm, 48, 0x620a_6450_4bc7_8c8d),
    (VaMode::LoopFm, 84, 0x1a58_7bd1_ec9e_d042),
    (VaMode::SoftSync, 48, 0x08e9_a681_9062_1129),
    (VaMode::SoftSync, 84, 0x91c2_07b0_480f_bb78),
];

fn plays_as_before() {
    for (mode, note, want) in BEFORE {
        assert_eq!(
            print(&take(note, |b| scene(note, b, mode))),
            want,
            "{mode:?} note {note}"
        );
    }
}

/// NOISE (ADR 0197) on MIX, LEVEL 0.6, its KIND stepping through all four
/// every 50 blocks.
fn noisy(b: usize) -> VaParams {
    VaParams {
        noise_kind: NoiseKind::ALL[b / 50 % 4],
        noise: 0.6,
        ..scene(48, b, VaMode::Mix)
    }
}

/// `noisy`'s print with NOISE's pass in place (no door).
const NOISY: u64 = 0xf7d4_3790_4325_454f;

#[cfg(not(all(feature = "bank2", feature = "test-support")))]
#[test]
fn the_door_modes_play_as_before_with_no_door() {
    plays_as_before();
    assert_eq!(print(&take(48, noisy)), NOISY, "NOISE");
}

/// One test: the door is a process-wide static.
#[cfg(all(feature = "bank2", feature = "test-support"))]
#[test]
fn the_door_modes_play_through_the_door_and_are_silent_closed() {
    use chimera_engine::bank2::DOOR_CELL;
    assert!(!DOOR_CELL.is_open());
    // Closed, the whole block is bank 2's (ADR 0414): every MODE, NOISE
    // with it, is silent from the first block, and the voice ends there.
    let silent =
        |blocks: &[[f32; BLOCK_SIZE]]| blocks.iter().flatten().all(|&sample| sample == 0.0);
    for mode in VaMode::ALL {
        for note in [48, 84] {
            assert!(
                silent(&take(note, |b| scene(note, b, mode))),
                "{mode:?} note {note}"
            );
        }
    }
    assert!(silent(&take(48, noisy)), "NOISE closed");
    let mut slot = Box::new(MaybeUninit::<VaEngine>::uninit());
    let e = VaEngine::init_in_place(&mut slot);
    let p = scene(48, 0, VaMode::Mix);
    e.note_on(48, &p, PartId::new(0).unwrap(), SR);
    e.render(&mut [0.0; BLOCK_SIZE], &p, SR);
    assert!(!e.is_active(), "a closed block ends the voice");
    // Open: bit for bit as before.
    DOOR_CELL.open_host();
    plays_as_before();
    assert_eq!(print(&take(48, noisy)), NOISY, "NOISE through the door");
    DOOR_CELL.close();
}
