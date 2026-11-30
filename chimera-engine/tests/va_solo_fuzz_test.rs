// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! VA's saw solo (ADR 0283) fuzzed (`va_fuzz`): every scene plays twice
//! in one tree, the solos taken where they may and then every plain block
//! forced to its pair (`ForcePairs`), and each block's bits must match.
//! The first `PINNED` scenes' digests must also be those origin/0.4
//! `807e740d` played, before the solo: the pairs' own path can't drift
//! either. With bank 2 the scenes open and close its door mid-note; without
//! it (the door absent) they play bank 1's own renders. A process-wide
//! door: one test in its own binary.

mod va_fuzz;

use chimera_engine::dsp::va::Played;
use chimera_engine::dsp::va::osc::SAW_ANCHOR;
use chimera_engine::dsp::va::osc::solo::ForcePairs;

/// Scenes played: about a second in `just check`.
const SCENES: u64 = 400;
/// Scenes pinned to 807e740d's digests.
const PINNED: usize = 64;

#[cfg(feature = "bank2")]
fn door(open: bool) {
    use chimera_engine::bank2::DOOR_CELL;
    if open {
        DOOR_CELL.open_host()
    } else {
        DOOR_CELL.close()
    }
}

/// No door: bank 1 plays everything.
#[cfg(not(feature = "bank2"))]
fn door(_: bool) {}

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
    // the fuzz reaches the solo: a good share of its plain blocks
    assert!(alone > 5_000, "only {alone} solo blocks");
}

/// `va_fuzz::digest` of scenes `0..PINNED` at origin/0.4 `807e740d`,
/// door toggled (`bank2`, `test-support`). Re-taken on bugs-d when SYNC's
/// slave started on the master's phase at a MODE swap (private #670, ADR 0310):
/// the scenes that change MODE into SYNC moved; and for AM's corrected
/// product (private #660, ADR 0321): the scenes that play AM.
#[cfg(feature = "bank2")]
const DIGESTS: [u64; PINNED] = [
    0xda5eda69b4c38822,
    0xe4eab08dcfbdbbe5,
    0x965cf6ba43a1ac6f,
    0xad953ce2690cb38c,
    0xc837799a2b56410b,
    0xf1541d3b05712396,
    0x9404e6e48a6f2583,
    0x3a448d7110e10ba4,
    0x3a690b60ec152e49,
    0xdc8950b2c5080582,
    0xd0cf174e99804312,
    0xc10bc9ab6532988c,
    0x85157cd57d2e941d,
    0x771596ed9eab75a2,
    0xbefb598e23b21892,
    0x41eb2768589294b8,
    0x568d0f4ea5abc022,
    0x5b62828a0210f2e6,
    0xbc9fe34a3221ccd1,
    0xf1f91cf6ad2a2f4d,
    0x645bcd736c0e07bb,
    0x830db1bffd5218ef,
    0x15311718e27d0e81,
    0x675ca4214b34fb3f,
    0xda51a4322ba95480,
    0xe24461393c89916e,
    0xde104d27f75eaea0,
    0xa7cd2adc06a670bf,
    0x6858c3989d113462,
    0x02cb389be25702f0,
    0x087fd415064ce0aa,
    0x5a87020de2b65dc8,
    0xb48bc1368a940dc1,
    0xa83adc60533694a5,
    0xd02f1f73739697af,
    0xeb650654c810040b,
    0x2efc15ba131b3d8f,
    0x305be15814c8b362,
    0x1c3ff91b42791c2b,
    0x1558714593b5223b,
    0x407a8bc898ab246b,
    0xb483854eb23f3cbc,
    0xf3f901589b7cd100,
    0x766ff1ffce9bd8c2,
    0xa952f439d3095551,
    0xd4b900583f7f92d8,
    0xe9719702cfb02690,
    0x0e11ca0b6a0f661f,
    0xad5de5f3b6da1ce6,
    0x71c73adfcfd5ef3e,
    0x74ff81b57c21acde,
    0x32f02ea8a1eea77f,
    0x5c8f3f9bc9debec1,
    0x2c2193dd30b87fa0,
    0x7107389b3b40d629,
    0x73e5747fc4bc4c2e,
    0xd91465686dddea37,
    0xff75d98f3f27b54b,
    0x5a04d0fd753a2986,
    0xa7cc860ccabeb2f2,
    0x84044e790faa50bf,
    0x4e7f825a5fbef847,
    0x01287a837502415d,
    0x7e2350af8af9eeda,
];

/// `va_fuzz::digest` of scenes `0..PINNED` at origin/0.4 `807e740d`, no
/// door (`test-support`), re-taken as the bank-2 table was (private #670).
#[cfg(not(feature = "bank2"))]
const DIGESTS: [u64; PINNED] = [
    0xda5eda69b4c38822,
    0xc0c51ee8eaba87b8,
    0x965cf6ba43a1ac6f,
    0x0460420cea358d28,
    0xc837799a2b56410b,
    0x93390022b607b4ba,
    0x9404e6e48a6f2583,
    0x3a448d7110e10ba4,
    0xd15d480742125cda,
    0xed907508d427fe84,
    0x9066bf3aabd01911,
    0xc10bc9ab6532988c,
    0x85157cd57d2e941d,
    0xce61d1bd6a2a013b,
    0xbefb598e23b21892,
    0x41eb2768589294b8,
    0xc83fb4acadb6cf4d,
    0x5b62828a0210f2e6,
    0xbc9fe34a3221ccd1,
    0xf1f91cf6ad2a2f4d,
    0x613b4c07985040e2,
    0x830db1bffd5218ef,
    0x15311718e27d0e81,
    0xc3381be2fd46daba,
    0xda51a4322ba95480,
    0x04402e796def992c,
    0x5dd0920f58fd4530,
    0x16421dfa72306d76,
    0x69a31ea78e1d7329,
    0x938f4379cb2751fc,
    0x087fd415064ce0aa,
    0xc65abcd31cb68cc0,
    0x8bc4a523332fa61e,
    0xf7aabb1b59e774bd,
    0xd02f1f73739697af,
    0x6302f8c051d2406f,
    0xcfb47ee68c050696,
    0x305be15814c8b362,
    0x5b3e3f4823f718e4,
    0x99a892b39494c545,
    0x407a8bc898ab246b,
    0xd1c05b7fcb1ceee9,
    0xd08212566036d200,
    0x766ff1ffce9bd8c2,
    0x70cb5340a2d943f8,
    0x9b7fd7dc274986fb,
    0xf10fac33c3e249ca,
    0x0e11ca0b6a0f661f,
    0xad5de5f3b6da1ce6,
    0x0bfc46bbdd99145a,
    0x8614b69ba537ab5e,
    0x32f02ea8a1eea77f,
    0x3e8b978bd53f3b8a,
    0x023857833f26e0fd,
    0xff548a9162d79dfa,
    0x73e5747fc4bc4c2e,
    0xd91465686dddea37,
    0xfd3280f562ccef8a,
    0x64daa8186862f6b8,
    0x41a02a0c76b3f6e2,
    0x03af7a5478499ce4,
    0x98c448b511fb0ef5,
    0x00dbeb60f07bfeaa,
    0x244f0a7de71a8fc0,
];
