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
    0x5d59197081eb6830,
    0x965cf6ba43a1ac6f,
    0x53069f467315a07f,
    0x02808816736f7848,
    0x789874ed1c619d35,
    0x9404e6e48a6f2583,
    0x1703110b1c714ef2,
    0xaef9677e99de6861,
    0xdc8950b2c5080582,
    0x3a159613959260b5,
    0xc10bc9ab6532988c,
    0x5be76145838272c0,
    0x771596ed9eab75a2,
    0x1ddcc0a7aa98b813,
    0x41eb2768589294b8,
    0xf30e9486a3a69b39,
    0x5b62828a0210f2e6,
    0xa8aa81a134d2f3a1,
    0xf1f91cf6ad2a2f4d,
    0xcd5e27e7f3db70af,
    0xe041f5c10e572bab,
    0x0e3e527ebf948a5f,
    0x675ca4214b34fb3f,
    0xda51a4322ba95480,
    0x995b62fd1f266823,
    0xd2388b326e62b1e3,
    0x5d926e90f1fc1f48,
    0x6858c3989d113462,
    0x605b10719721164f,
    0x6665342bdf2ba76d,
    0x22657b11514ae364,
    0xbb3dd697662064db,
    0xa83adc60533694a5,
    0x1763447612fc1814,
    0xac3104d257e3c145,
    0xcee092781533cd2f,
    0x51dc7dcc05ac8ae1,
    0x836e266e13e493eb,
    0xa998e5c873332d80,
    0x99d5334bc9699cd4,
    0xcf25d14a184ca368,
    0xf3f901589b7cd100,
    0x766ff1ffce9bd8c2,
    0x08ef7e53b335f073,
    0x6f2abd768db4c5e4,
    0xc496b20e76163fad,
    0x0e11ca0b6a0f661f,
    0xad5de5f3b6da1ce6,
    0x779658f54849385d,
    0x74ff81b57c21acde,
    0xdc33bbd998f08cc5,
    0x1eafe51cc5fd16e6,
    0x2c2193dd30b87fa0,
    0x7107389b3b40d629,
    0x73e5747fc4bc4c2e,
    0xe6dbe2067b33b961,
    0x3db543642341a59e,
    0x7c20238b680e4e8c,
    0xa7cc860ccabeb2f2,
    0xad48b49a2552f4ff,
    0x18f094a344ddcd35,
    0xbbb8336f8735612f,
    0xdbbe4eddd7916782,
];

/// `va_fuzz::digest` of scenes `0..PINNED` at origin/0.4 `807e740d`, no
/// door (`test-support`), re-taken as the bank-2 table was (private #670).
#[cfg(not(feature = "bank2"))]
const DIGESTS: [u64; PINNED] = [
    0xda5eda69b4c38822,
    0x4b7cfe5a4006f855,
    0x965cf6ba43a1ac6f,
    0x37992f65046e8f0a,
    0x02808816736f7848,
    0x1f37012b451cbcca,
    0x9404e6e48a6f2583,
    0x1703110b1c714ef2,
    0xd15d480742125cda,
    0xed907508d427fe84,
    0xf1b5d53b08fe0a21,
    0xc10bc9ab6532988c,
    0x5be76145838272c0,
    0xce61d1bd6a2a013b,
    0x1ddcc0a7aa98b813,
    0x6a0422039141ff78,
    0x10e1e184248318b9,
    0x5b62828a0210f2e6,
    0xa8aa81a134d2f3a1,
    0xf1f91cf6ad2a2f4d,
    0x611917c61bb75e19,
    0xe041f5c10e572bab,
    0x9bf55c5636d54073,
    0xc3381be2fd46daba,
    0xda51a4322ba95480,
    0xb8d31ca0abea6814,
    0xa21ca6a49b38656f,
    0x93311576fe9c438f,
    0xfd5a92da9dfe9489,
    0xfc09938ea0295ff3,
    0x6665342bdf2ba76d,
    0x93d015447509d544,
    0xcf9271a45df2560d,
    0xf7aabb1b59e774bd,
    0x1763447612fc1814,
    0x6302f8c051d2406f,
    0x16c887821f028e38,
    0x51dc7dcc05ac8ae1,
    0x4926580945bd3a24,
    0xce9130a3b0f4eaef,
    0x99d5334bc9699cd4,
    0x517688df4363a3b9,
    0xd08212566036d200,
    0xd8a78bd1f2b9874a,
    0x378791dee7c63c28,
    0x9b7fd7dc274986fb,
    0xb7a999a37820e13f,
    0x0e11ca0b6a0f661f,
    0xad5de5f3b6da1ce6,
    0x0c9f134c2fe2f225,
    0x4356c8628abf046e,
    0xdc33bbd998f08cc5,
    0x0f7545d6a0ba36c9,
    0x023857833f26e0fd,
    0xff548a9162d79dfa,
    0x73e5747fc4bc4c2e,
    0xf6172f029e512a6a,
    0xbfe547d37d41e4d5,
    0x1d6b6ab259901d8c,
    0x41a02a0c76b3f6e2,
    0xb109ed624a0a2082,
    0xeb5f3732f3636f07,
    0x7a4d32f8a9ff2b64,
    0xced8d4baaa8cdd9f,
];
