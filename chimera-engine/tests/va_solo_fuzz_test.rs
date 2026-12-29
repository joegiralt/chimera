// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! VA's saw solo (ADR 0283) fuzzed (`va_fuzz`): every scene plays twice
//! in one tree, the solos taken where they may and then every plain block
//! forced to its pair (`ForcePairs`), and each block's bits must match.
//! The first `PINNED` scenes' digests must also be those origin/0.4
//! `807e740d` played, before the solo: the pairs' own path can't drift
//! either. With bank 2 its door stays open through every scene: closed, VA
//! is silent (ADR 0414; `va_door_test`), so the open door must play what
//! bank 1's own renders play without it. A process-wide door: one test in
//! its own binary.

mod va_fuzz;

use chimera_engine::dsp::va::Played;
use chimera_engine::dsp::va::osc::SAW_ANCHOR;
use chimera_engine::dsp::va::osc::solo::ForcePairs;

/// Scenes played: about a second in `just check`.
const SCENES: u64 = 400;
/// Scenes pinned to 807e740d's digests.
const PINNED: usize = 64;

/// Open whatever the scene asks (a no-op without the door): the scenes'
/// mid-note toggles still draw their numbers, so each plays as pinned.
fn door(_: bool) {
    #[cfg(feature = "bank2")]
    chimera_engine::bank2::DOOR_CELL.open_host();
}

#[test]
fn solos_play_their_pairs_and_807e740d_bit_for_bit() {
    assert_eq!(va_fuzz::SAW, SAW_ANCHOR.get());
    let mut alone = 0;
    for seed in 0..SCENES {
        let solos = va_fuzz::play(seed, door, |e| {
            alone += e
                .played()
                .iter()
                .filter(|x| **x == Some(Played::Alone))
                .count();
        });
        let pairs = {
            let _pairs = ForcePairs::engage();
            va_fuzz::play(seed, door, |_| {})
        };
        if let Some(b) = solos.iter().zip(&pairs).position(|(a, b)| a != b) {
            panic!("scene {seed}: block {b}: the solo differs from its pair");
        }
        if std::env::var_os("VA_FUZZ_PRINT").is_some() && (seed as usize) < PINNED {
            println!("    0x{:016x},", va_fuzz::digest(&solos));
        } else if let Some(&want) = DIGESTS.get(seed as usize) {
            assert_eq!(
                va_fuzz::digest(&solos),
                want,
                "scene {seed}: not as at 807e740d"
            );
        }
    }
    #[cfg(feature = "bank2")]
    chimera_engine::bank2::DOOR_CELL.close();
    // the fuzz reaches the solo: a good share of its plain blocks
    assert!(alone > 5_000, "only {alone} solo blocks");
}

/// `va_fuzz::digest` of scenes `0..PINNED` at origin/0.4 `807e740d`, no
/// door (`test-support`), re-taken as the bank-2 table was (private #670).
const DIGESTS: [u64; PINNED] = [
    0xda5eda69b4c38822,
    0xa3ead584ca6479b2,
    0x965cf6ba43a1ac6f,
    0x37992f65046e8f0a,
    0xc837799a2b56410b,
    0x1f37012b451cbcca,
    0x9404e6e48a6f2583,
    0x3a448d7110e10ba4,
    0xd15d480742125cda,
    0xed907508d427fe84,
    0x9066bf3aabd01911,
    0xc10bc9ab6532988c,
    0x85157cd57d2e941d,
    0xce61d1bd6a2a013b,
    0x1ddcc0a7aa98b813,
    0x41eb2768589294b8,
    0x10e1e184248318b9,
    0x5b62828a0210f2e6,
    0xbc9fe34a3221ccd1,
    0xf1f91cf6ad2a2f4d,
    0x613b4c07985040e2,
    0xcaba6406d6f35af1,
    0x15311718e27d0e81,
    0xc3381be2fd46daba,
    0xda51a4322ba95480,
    0xb8d31ca0abea6814,
    0xa21ca6a49b38656f,
    0x9da5c7ce9d50c422,
    0x69a31ea78e1d7329,
    0x938f4379cb2751fc,
    0x087fd415064ce0aa,
    0xc65abcd31cb68cc0,
    0x8bc4a523332fa61e,
    0xf7aabb1b59e774bd,
    0x37cd94b1c26adc1f,
    0x6302f8c051d2406f,
    0xcfb47ee68c050696,
    0x6f737824917eaa7a,
    0x4926580945bd3a24,
    0x99a892b39494c545,
    0x407a8bc898ab246b,
    0xd1c05b7fcb1ceee9,
    0xd08212566036d200,
    0x766ff1ffce9bd8c2,
    0x378791dee7c63c28,
    0x9b7fd7dc274986fb,
    0xf10fac33c3e249ca,
    0x0e11ca0b6a0f661f,
    0xad5de5f3b6da1ce6,
    0x0c9f134c2fe2f225,
    0x4356c8628abf046e,
    0x32f02ea8a1eea77f,
    0x0f7545d6a0ba36c9,
    0x023857833f26e0fd,
    0xff548a9162d79dfa,
    0x73e5747fc4bc4c2e,
    0xd91465686dddea37,
    0xd1c4f1793e55b2e1,
    0x1d6b6ab259901d8c,
    0x41a02a0c76b3f6e2,
    0x317847966b6068a4,
    0x98c448b511fb0ef5,
    0x6ebc0c55c61d1fa0,
    0x244f0a7de71a8fc0,
];
