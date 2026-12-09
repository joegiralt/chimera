// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! VARIETY through the `Instrument` (ADR 0372): at pad 0 a kit plays as
//! it did, bit for bit, whatever KIT VARIETY is; with VARIETY every
//! strike draws again (a CUT re-hit too) and a hit's draw holds while it
//! rings; the Part's hit seeds run as they did.
//! On the TONE kit (`Kit::tone`, INIT's before ADR 0387).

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
    let mut varied = Kit::tone();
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
    let mut rig = drum_rig(&mut writer, PLAY_BUDGET, &Kit::tone(), played);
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
    let (plain, seed) = render(&Kit::tone(), &GROOVE, 40, 640);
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
    let (plain, seed) = render(&Kit::tone(), &GROOVE, 40, 640);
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
    let base = Kit::tone();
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

/// The loudest hit through the full engine (design § 9): over 48 hits
/// at pad 127, at KIT 100 % and 200 %, the loudest varied hit peaks at
/// most 0.5 dB over the loudest hit as set, but KICK's, whose harder
/// hits are louder (owner, 2026-12-03): its CLICK and DRIVE rise with
/// the hit, up to 2 dB (1.27 and 1.85 measured). The level gain itself
/// only falls. The loudest, not hit by hit: a noisy machine's peak moves
/// a few dB with its grains' places alone.
#[test]
fn the_loudest_varied_hit_stays_near_the_hit_as_set() {
    use chimera_core::dsp::drum::types::{ChokeGroup, KnobSet, Machine, Pad, Pan};
    use chimera_core::dsp::tape_engine::params::Retrig;
    const HITS: usize = 48;
    const EVERY: usize = 60;
    let loudest = |played: &Kit| -> f32 {
        let (out, _) = render(played, &[0], EVERY, HITS * EVERY);
        out.iter().fold(0f32, |most, sample| most.max(sample.abs()))
    };
    for machine in Machine::ALL {
        let mut as_set = Kit::tone();
        *as_set.pad_mut(PadId::ALL[0]) = Pad::new(
            machine,
            KnobSet::defaults(machine),
            U7::MAX,
            Pan::CENTRE,
            ChokeGroup::Off,
            Retrig::Cut,
        );
        let plain = loudest(&as_set);
        for pct in [100, 200] {
            let mut varied = as_set;
            varied
                .pad_mut(PadId::ALL[0])
                .set_variety(Variety::new(U7::MAX));
            varied.set_variety(KitVariety::new(pct).unwrap());
            let over = 20.0 * (loudest(&varied) / plain).log10();
            let most = if machine == Machine::ToneKick {
                2.0
            } else {
                0.5
            };
            assert!(
                over <= most,
                "{machine:?} at KIT {pct} %: {over:+.2} dB over as set"
            );
            // Harder is louder: the hardest kick peaks over the hit as set.
            if machine == Machine::ToneKick {
                assert!(
                    over > 0.0,
                    "KICK at KIT {pct} %: {over:+.2} dB, never over as set"
                );
            }
        }
    }
}

/// The view's hit carries its pitch flag (ADR 0372): a kit note's pitch
/// may move, a TONAL note's never; its amount is pad × KIT.
#[test]
fn a_tonal_note_strikes_with_its_pitch_fixed() {
    use chimera_core::MidiNote;
    use chimera_core::dsp::drum::types::Tonal;
    let mut tonal = kit(100, 150);
    tonal.set_tonal(Tonal::Pad(PadId::ALL[0]));
    let mut writer = common::drum::locked(&WRITER);
    let _rig = drum_rig(&mut writer, PLAY_BUDGET, &Kit::tone(), &tonal);
    let struck = |note: u8| {
        KIT_VIEW
            .hit(PartId::ALL[0], MidiNote::new(note).unwrap())
            .unwrap()
            .variety()
    };
    for note in [0, 5, 11] {
        assert!(struck(note).pitch(), "kit note {note}");
        assert_eq!(struck(note).amount(), 150);
    }
    for note in [12, 60, 100] {
        assert!(!struck(note).pitch(), "TONAL note {note}");
        assert_eq!(struck(note).amount(), 150);
    }
}
