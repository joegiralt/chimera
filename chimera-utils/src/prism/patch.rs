// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Playing a phrase: every note starts all its Sound's tones, a tone that
//! has finished hands itself back, and the dry mix runs through Chimera's
//! real chorus and reverb (`FxBus`), their returns added at unity.

use super::tone::{RATE, Tone, ToneParams};
use chimera_core::dsp::Stereo;
use chimera_core::dsp::fx_bus::{FX_SENDS, FxBus, FxParams};
use chimera_core::dsp::rev::sync::Tempo;
use chimera_core::dsp::reverb::{KnobMemory, ReverbType};
use chimera_hal::{BLOCK_SIZE, SAMPLE_RATE};
use std::mem::MaybeUninit;

pub struct Patch {
    pub name: &'static str,
    pub tones: Vec<ToneParams>,
    /// Send levels, 0 … 1.
    pub chorus: f32,
    pub reverb: f32,
}

pub struct Phrase {
    pub name: &'static str,
    /// (start s, note, velocity 0 … 1, length s).
    pub notes: Vec<(f64, u8, f32, f64)>,
    pub len_s: f64,
}

pub struct Take {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub most_tones: usize,
    /// Live tones at each block's start.
    pub tones_per_block: Vec<usize>,
}

impl Take {
    pub fn tones_at(&self, at_s: f64) -> usize {
        let block = (at_s * f64::from(RATE)) as usize / BLOCK_SIZE;
        self.tones_per_block.get(block).copied().unwrap_or(0)
    }
}

/// The reverb's tail after the phrase ends.
const TAIL_S: f64 = 3.0;

struct Sounding {
    tone: Tone,
    release_block: usize,
}

fn block_of(at_s: f64) -> usize {
    (at_s * f64::from(RATE)) as usize / BLOCK_SIZE
}

/// Note times fall on 64-sample block starts (1.3 ms).
pub fn play(patch: &Patch, phrase: &Phrase) -> Take {
    let blocks = block_of(phrase.len_s + TAIL_S) + 1;
    let mut fx = FxParams::default();
    fx.reverb = fx.reverb.with_type(ReverbType::Hall, &KnobMemory::new());
    let mut slot = Box::new(MaybeUninit::<FxBus>::uninit());
    let bus = FxBus::init_in_place(&mut slot);
    let mut sounding: Vec<Sounding> = Vec::new();
    let mut take = Take {
        left: Vec::with_capacity(blocks * BLOCK_SIZE),
        right: Vec::with_capacity(blocks * BLOCK_SIZE),
        most_tones: 0,
        tones_per_block: Vec::with_capacity(blocks),
    };
    for block in 0..blocks {
        for &(start_s, note, vel, len_s) in &phrase.notes {
            if block_of(start_s) == block {
                let release_block = block_of(start_s + len_s);
                sounding.extend(patch.tones.iter().map(|params| Sounding {
                    tone: Tone::start(params, note, vel),
                    release_block,
                }));
            }
        }
        for held in &mut sounding {
            if held.release_block == block {
                held.tone.release();
            }
        }
        take.tones_per_block.push(sounding.len());
        take.most_tones = take.most_tones.max(sounding.len());
        let mut dry_l = [0.0f32; BLOCK_SIZE];
        let mut dry_r = [0.0f32; BLOCK_SIZE];
        for held in &mut sounding {
            held.tone.render(&mut dry_l, &mut dry_r);
        }
        sounding.retain(|held| !held.tone.done());
        let mut sends = [[0.0f32; BLOCK_SIZE]; FX_SENDS];
        for idx in 0..BLOCK_SIZE {
            let mono = 0.5 * (dry_l[idx] + dry_r[idx]);
            sends[0][idx] = mono * patch.chorus;
            sends[2][idx] = mono * patch.reverb;
        }
        let mut ret = Stereo::SILENT;
        bus.process(&mut sends, &fx, Tempo::DEFAULT, SAMPLE_RATE, &mut ret);
        take.left
            .extend((0..BLOCK_SIZE).map(|idx| dry_l[idx] + ret.l[idx]));
        take.right
            .extend((0..BLOCK_SIZE).map(|idx| dry_r[idx] + ret.r[idx]));
    }
    take
}
