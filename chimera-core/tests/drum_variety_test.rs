// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! VARIETY through the `Instrument` (ADR 0372): at pad 0 a kit plays as
//! it did, bit for bit, whatever KIT VARIETY is; with VARIETY every
//! strike draws again (a CUT re-hit too) and a hit's draw holds while it
//! rings; the Part's hit seeds run as they did.

mod common;

use std::sync::{LazyLock, Mutex};

use chimera_core::dsp::drum::types::{Kit, KitVariety, PadId, Variety};
use chimera_core::dsp::drum::view::{KIT_VIEW, KitWriter};
use chimera_core::project::PartId;
use chimera_hal::BLOCK_SIZE;
use chimera_midi::value::U7;
use common::drum::{PLAY_BUDGET, drum_rig};

static WRITER: LazyLock<Mutex<KitWriter>> =
    LazyLock::new(|| Mutex::new(KitWriter::take().expect("the kit writer, once")));

/// Every pad at `amount`, KIT at `pct`.
fn kit(amount: u8, pct: u8) -> Kit {
    let mut varied = Kit::DEFAULT;
    for each in PadId::ALL {
        varied
            .pad_mut(each)
            .set_variety(Variety::new(U7::new(amount).unwrap()));
    }
    varied.set_variety(KitVariety::new(pct).unwrap());
    varied
}

/// Pair 1's L/R: `notes` struck, one a block from block 0, each played
/// `every` blocks apart for `blocks` blocks; and the Part's next seed.
fn render(played: &Kit, notes: &[u8], every: usize, blocks: usize) -> (Vec<f32>, u32) {
    let mut writer = common::drum::locked(&WRITER);
    let mut rig = drum_rig(&mut writer, PLAY_BUDGET, &Kit::DEFAULT, played);
    let mut out = Vec::new();
    for block in 0..blocks {
        if block % every == 0 {
            let note = notes[(block / every) % notes.len()];
            rig.note_on_vel(0, note, 100);
        }
        rig.render(1);
        out.extend_from_slice(&rig.out()[0]);
    }
    let seed = KIT_VIEW.next_seed(PartId::ALL[0]).get();
    (out, seed)
}

const GROOVE: [u8; 8] = [0, 7, 1, 7, 0, 8, 1, 11];

#[test]
fn at_pad_zero_any_kit_scale_plays_bit_for_bit() {
    let (plain, seed) = render(&Kit::DEFAULT, &GROOVE, 40, 640);
    assert!(plain.iter().any(|x| x.abs() > 1e-3), "silent");
    for pct in [0, 100, 200] {
        let (got, got_seed) = render(&kit(0, pct), &GROOVE, 40, 640);
        assert!(
            got.iter()
                .zip(&plain)
                .all(|(got, want)| got.to_bits() == want.to_bits()),
            "KIT {pct} %"
        );
        assert_eq!(got_seed, seed, "KIT {pct} %: the seed sequence");
    }
}

#[test]
fn variety_moves_the_hits_and_keeps_the_seed_sequence() {
    let (plain, seed) = render(&Kit::DEFAULT, &GROOVE, 40, 640);
    let (varied, varied_seed) = render(&kit(127, 100), &GROOVE, 40, 640);
    assert_ne!(plain, varied);
    assert_eq!(varied_seed, seed, "VARIETY draws on its own stream");
    // KIT 0 % turns every pad off.
    let (off, _) = render(&kit(127, 0), &GROOVE, 40, 640);
    assert!(
        off.iter()
            .zip(&plain)
            .all(|(got, want)| got.to_bits() == want.to_bits())
    );
}

/// Pad 3's IMPULSE (no noise) CUT-retriggered every 40 blocks: each
/// strike draws again, so no two hits are alike; at 0 every re-hit is the
/// second's (the first has no hit to cut).
#[test]
fn every_strike_draws_again() {
    let hits = |amount: u8| {
        let (out, _) = render(&kit(amount, 100), &[2], 40, 200);
        let len = 40 * BLOCK_SIZE * 2;
        out.chunks(len)
            .skip(1)
            .map(<[f32]>::to_vec)
            .collect::<Vec<_>>()
    };
    let same = hits(0);
    assert!(
        same.windows(2).all(|pair| pair[0] == pair[1]),
        "at 0 the hits differ"
    );
    let varied = hits(127);
    for first in 0..varied.len() {
        for second in first + 1..varied.len() {
            assert_ne!(
                varied[first], varied[second],
                "hits {first} and {second} alike"
            );
        }
    }
}

/// Pad `pad` of `played` struck alone: its pair 1 peak over half a second, dB.
/// A hit's peak, not its RMS: a longer DECAY is not a louder hit.
fn pad_peak(played: &Kit, pad: PadId) -> f32 {
    let (out, _) = render(played, &[pad.index() as u8], 800, 750);
    20.0 * out
        .iter()
        .fold(0f32, |most, x| most.max(x.abs()))
        .max(1e-10)
        .log10()
}

/// A WILD KIT roll never leaves a pad silent or deafening: its peak
/// within `randomize_test`'s −24..+12 dB of the pad as voiced.
#[test]
fn a_wild_kit_roll_plays_never_silent_never_deafening() {
    use chimera_core::randomize::kern::roll_kit;
    use chimera_core::randomize::{Amount, Randomize, Seed, Target};
    let base = Kit::DEFAULT;
    let voiced: Vec<f32> = PadId::ALL
        .iter()
        .map(|&each| pad_peak(&base, each))
        .collect();
    for seed in 0..48 {
        let wild = Amount::new(3);
        let rolls = Randomize {
            osc: wild,
            env: wild,
            tone: wild,
            mods: wild,
            seed: Seed::new(seed),
            target: Target::Kit,
        };
        let mut rolled = base;
        roll_kit(&mut rolled, &base, PadId::ALL[0], &rolls);
        for (pad, was) in PadId::ALL.into_iter().zip(&voiced) {
            let now = pad_peak(&rolled, pad);
            assert!(
                (was - 24.0..=was + 12.0).contains(&now),
                "seed {seed} pad {}: {now:.1} dB against {was:.1}",
                pad.index() + 1
            );
        }
    }
}
