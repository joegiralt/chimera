// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! What a PRISM note plays: bank 2's (`bank2.x` globs this module and the
//! tones' own), reached from bank 1 only through `PrismDoor`. Each tone
//! reads its settings a block from the Sound; the voice's mono `out` is
//! the tones' left and right summed at `MIX_GAIN` (the chain is mono per
//! voice).
//!
//! A loop's period is built for the note's own pitch in its first block,
//! one inverse FFT a build (ADR 0412), a fifth of a block: the note's start
//! bills it (`budget::LOOP_BUILD`, `instrument::onsets`), so a chord of
//! loops starts over as many blocks as their builds need.

use super::engine::PrismEngine;
use super::params::settings;
use super::tone::ToneSettings;
use crate::addr::Tone;
use crate::dsp::xorshift32;
use crate::hw::BLOCK_SIZE;
use crate::params::ParamSnapshot;

/// The tones' L + R into the voice's mono: a centred tone plays each
/// channel at the prototype's level (its `cos(π/4)` a side), through
/// the Part's centre pan (`sin(π/4)`, so 1/√2 undoes the sum's √2) and
/// the neutral OUT LEVEL 0.8 and Part LEVEL 0.8 (÷ 0.64): the prototype's
/// levels were set by ear at unity.
const MIX_GAIN: f32 = core::f32::consts::FRAC_1_SQRT_2 / (0.8 * 0.8);

/// Each tone's draws apart from the others'.
const TONE_SEEDS: [u32; 4] = [0, 0x9E37_79B9, 0x3C6E_F372, 0xDAA6_6D2B];

/// Tone `tone` as this engine plays it: its settings with the pitch
/// offset on COARSE.
#[inline(always)]
fn tone_settings(engine: &PrismEngine, params: &ParamSnapshot, tone: Tone) -> ToneSettings {
    let mut tone_settings = settings(params, tone);
    tone_settings.coarse_st += engine.pitch_st;
    tone_settings
}

#[inline(never)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_prism.kern.note_on"))]
pub fn note_on(engine: &mut PrismEngine, note: u8, vel: f32, params: &ParamSnapshot) {
    let seed = xorshift32(&mut engine.seed);
    for tone in Tone::ALL {
        let plays = tone_settings(engine, params, tone);
        let (Some(state), Some(offset)) = (
            engine.tones.get_mut(tone.index()),
            TONE_SEEDS.get(tone.index()),
        ) else {
            continue;
        };
        if plays.plays(note) {
            state.begin(&plays, note, vel, seed ^ offset);
        } else {
            state.stop();
        }
    }
}

#[inline(never)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_prism.kern.note_off")
)]
pub fn note_off(engine: &mut PrismEngine) {
    for tone in &mut engine.tones {
        tone.release();
    }
}

#[inline(never)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_prism.kern.render"))]
pub fn render(engine: &mut PrismEngine, out: &mut [f32; BLOCK_SIZE], params: &ParamSnapshot) {
    let mut left = [0.0f32; BLOCK_SIZE];
    let mut right = [0.0f32; BLOCK_SIZE];
    for tone in Tone::ALL {
        if !engine
            .tones
            .get(tone.index())
            .is_some_and(|state| state.sounding())
        {
            continue;
        }
        let plays = tone_settings(engine, params, tone);
        let Some(state) = engine.tones.get_mut(tone.index()) else {
            continue;
        };
        state.build(&plays);
        state.render(&plays, &mut left, &mut right);
    }
    for (sample, (left, right)) in out.iter_mut().zip(left.iter().zip(right.iter())) {
        *sample = (left + right) * MIX_GAIN;
    }
}
