// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! What a PRISM note plays: bank 2's (`bank2.x` globs this module and the
//! tones' own), reached from bank 1 only through `PrismDoor`. Each tone
//! reads its settings a block from the Sound; the voice's mono `out` is
//! the tones' left and right summed at `MIX_GAIN` (the chain is mono per
//! voice).
//!
//! A loop's period is built for the note's own pitch, one inverse FFT a
//! build (ADR 0412). A chord of vowel tones would build them all in one
//! block, so the audio block runs at most `BUILDS_PER_BLOCK`; past them a
//! tone plays silence and builds in a later block.

use super::engine::PrismEngine;
use super::params::settings;
use super::tone::ToneSettings;
use crate::addr::Tone;
use crate::dsp::xorshift32;
use crate::hw::BLOCK_SIZE;
use crate::params::ParamSnapshot;

/// The loop builds an audio block may run: one, as TAPE's STRETCH runs
/// one period search a block (ADR 0211). A build is 9.9 µs on the host:
/// 130–170 k cycles at ALGO's unit/host ratio, about 45 k by its
/// arithmetic (1,024 butterflies, a vowel's 381 `expf`), so a third of a
/// 512 k-cycle block at worst. A four-note chord of one loop tone each
/// starts its last loop four blocks (5 ms) late, behind its other tones;
/// the unit's reading may allow two (PRISM plan Task 9).
pub const BUILDS_PER_BLOCK: u32 = 1;

/// The tones' L + R into the voice's mono: a centred tone plays each
/// channel at the prototype's level (its `cos(π/4)` a side), through
/// the Part's centre pan (`sin(π/4)`, so 1/√2 undoes the sum's √2) and
/// the neutral OUT LEVEL 0.8 and Part LEVEL 0.8 (÷ 0.64): the prototype's
/// levels were set by ear at unity.
const MIX_GAIN: f32 = core::f32::consts::FRAC_1_SQRT_2 / (0.8 * 0.8);

/// Each tone's draws apart from the others'.
const TONE_SEEDS: [u32; 4] = [0, 0x9E37_79B9, 0x3C6E_F372, 0xDAA6_6D2B];

/// The builds left in this block and its count, as TAPE's period
/// searches keep theirs (`stretch::period`): a voice rendering a second
/// time in one count has begun the next block.
#[cfg(not(any(test, feature = "test-support")))]
mod left {
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

    static LEFT: AtomicU32 = AtomicU32::new(super::BUILDS_PER_BLOCK);
    static COUNT: AtomicU32 = AtomicU32::new(1);

    pub fn get() -> u32 {
        LEFT.load(Relaxed)
    }
    pub fn set(builds: u32) {
        LEFT.store(builds, Relaxed);
    }
    pub fn count() -> u32 {
        COUNT.load(Relaxed)
    }
    pub fn set_count(count: u32) {
        COUNT.store(count, Relaxed);
    }
}

/// Per thread: parallel tests don't spend each other's.
#[cfg(any(test, feature = "test-support"))]
mod left {
    extern crate std;
    use core::cell::Cell;
    std::thread_local!(static LEFT: Cell<(u32, u32)> = const { Cell::new((super::BUILDS_PER_BLOCK, 1)) });
    pub fn get() -> u32 {
        LEFT.with(|cell| cell.get().0)
    }
    pub fn set(builds: u32) {
        LEFT.with(|cell| cell.set((builds, cell.get().1)));
    }
    pub fn count() -> u32 {
        LEFT.with(|cell| cell.get().1)
    }
    pub fn set_count(count: u32) {
        LEFT.with(|cell| cell.set((cell.get().0, count)));
    }
}

/// A PRISM voice's block begins, `seen` the count it last rendered in.
fn rendering(seen: &mut u32) {
    let count = left::count();
    if *seen == count {
        let next = count.wrapping_add(1).max(1);
        left::set_count(next);
        left::set(BUILDS_PER_BLOCK);
        *seen = next;
    } else {
        *seen = count;
    }
}

/// One of the block's builds, if any is left.
fn take_build() -> bool {
    let builds = left::get();
    if builds == 0 {
        return false;
    }
    left::set(builds - 1);
    true
}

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
    rendering(&mut engine.seen);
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
        if state.unbuilt() && take_build() {
            state.build(&plays);
        }
        state.render(&plays, &mut left, &mut right);
    }
    for (sample, (left, right)) in out.iter_mut().zip(left.iter().zip(right.iter())) {
        *sample = (left + right) * MIX_GAIN;
    }
}
