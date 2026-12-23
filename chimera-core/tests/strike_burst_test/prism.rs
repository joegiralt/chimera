// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM chords through the paced drain: a loop tone's period is built at
//! its note's start, a fifth of a block each (`budget::LOOP_BUILD`).

use chimera_core::addr::Tone;
use chimera_core::budget::LOOP_BUILD;
use chimera_core::dsp::prism::params::{ToneParams, Wave};
use chimera_core::dsp::prism::period::counted;
use chimera_core::dsp::prism::svf::FilterMode;
use chimera_core::instrument::ONSET_PERCENT;
use chimera_core::params::ParamSnapshot;

use super::*;

fn wave(code: u8) -> Wave {
    Wave::from_code(code).expect("a WAVE code")
}

/// BELL PAD's shape: a GLASS strike over a RING loop an octave up, two
/// filtered pads under them.
fn bell_pad() -> ParamSnapshot {
    let mut sound = ParamSnapshot::for_engine(EngineType::Prism);
    let prism = sound.prism_mut().expect("a PRISM Sound");
    let tones = [
        (Tone::A, 21, 0, FilterMode::Off),
        (Tone::B, 16, 12, FilterMode::Off),
        (Tone::C, 9, 0, FilterMode::Lp),
        (Tone::D, 15, 0, FilterMode::Lp),
    ];
    for (tone, code, coarse, filter) in tones {
        *prism.tone_mut(tone) = ToneParams {
            on: true,
            wave: wave(code),
            level: 40,
            coarse,
            filter,
            cutoff: 800.0,
            ..ToneParams::DEFAULT
        };
    }
    sound
}

/// VOICE STAC's shape: one AH loop, the costliest build at a low note.
fn vowel() -> ParamSnapshot {
    let mut sound = ParamSnapshot::for_engine(EngineType::Prism);
    *sound.prism_mut().expect("a PRISM Sound").tone_mut(Tone::A) = ToneParams {
        on: true,
        wave: wave(19),
        ..ToneParams::DEFAULT
    };
    sound
}

impl Rig {
    /// Every Part on `sound`, a block on: a note is judged on the bills
    /// its block's first recost read.
    fn play(&mut self, sound: &ParamSnapshot) {
        for part in &mut self.shared.parts {
            *part.params = sound.clone();
            part.params.out.sends = [SendLevel::OFF; 3];
        }
        self.block();
    }

    /// One block's work, in percent of the deadline: `block`'s model of
    /// the bookings and the starts' own, and the builds the block ran at
    /// `LOOP_BUILD` each; and its builds.
    fn block_built(&mut self) -> (f32, u32) {
        let before = counted::builds();
        let model = self.block();
        let builds = counted::builds() - before;
        let built = (builds * LOOP_BUILD.0) as f32 * 100.0 * 48_000.0 / self.hz as f32;
        (model + built, builds)
    }
}

/// The unit's Task 10 runs: chords of 3 to 8 keys struck at once, each
/// held, released and rung out on one rig (so the voices carry what the
/// last chord left), on either chip. Every key starts, and a block that
/// starts more than one, builds in, stays under ADR 0366's ceiling: a
/// chord's builds are paced as its starts. A block's first note starts
/// whatever the room (`a_full_queue_empties`), so a lone start is only
/// printed.
#[test]
fn a_chord_of_loops_is_paced_by_its_builds() {
    for (name, sound) in [("bell pad", bell_pad()), ("vowel", vowel())] {
        for hz in [CPU_HZ_REV_V, CPU_HZ_REV_Y] {
            let mut rig = Rig::new(EngineType::Prism, hz, Drain::Paced);
            rig.play(&sound);
            for size in 3..=8 {
                let keys = &KEYS[..size];
                rig.send(keys.iter().map(|&k| on(0, k)));
                // Each block's work, builds and starts.
                let held: Vec<(f32, u32, usize)> = (0..300)
                    .map(|_| {
                        let (work, builds) = rig.block_built();
                        (work, builds, rig.ons())
                    })
                    .collect();
                rig.send(keys.iter().map(|&k| off(0, k)));
                rig.run(900);
                let at = |&(work, builds, ons): &(f32, u32, usize)| {
                    format!("{work:.1} % ({ons} on, {builds} built)")
                };
                let starts: usize = held.iter().map(|block| block.2).sum();
                assert_eq!(starts, size, "{name} {hz} {size} keys: every key starts");
                let worst = |many: bool| {
                    let blocks = held.iter().filter(|block| (block.2 > 1) == many);
                    blocks.max_by(|one, other| one.0.total_cmp(&other.0))
                };
                let lone = worst(false).map_or(String::new(), at);
                println!("{name} {hz} {size} keys: lone start {lone}");
                if let Some(block) = worst(true) {
                    assert!(
                        block.0 <= ONSET_PERCENT as f32 + 0.5,
                        "{name} {hz} {size} keys: {}",
                        at(block)
                    );
                }
            }
        }
    }
}
