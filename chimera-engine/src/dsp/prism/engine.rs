// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM's engine, as a voice holds it: four tones, each started when its
//! key range holds the note. Bank 1's side: the tones' state, the bill and
//! the door stub. What sounds is bank 2's (`kern`, through `PrismDoor`);
//! closed, a PRISM note is silent and ends at once.

use core::mem::MaybeUninit;

use super::kern;
use super::tone::Tone;
use crate::budget::{PRISM_BASE, STRIKE_COST, TONE_COST};
use crate::hw::{BLOCK_SIZE, Cost};
use crate::params::ParamSnapshot;
use crate::voice_alloc::VoiceIdx;

pub const TONES: usize = 4;

const SEED: u32 = 0x5EED_0001;
/// A tone at rest, made at compile time: bank 1 calls no tone code.
const IDLE: Tone = Tone::new();

pub struct PrismEngine {
    pub(super) tones: [Tone; TONES],
    /// The pitch offset in semitones: the Part's PITCH and the unit's
    /// TUNING (`EngineSlot::set_pitch`).
    pub(super) pitch_st: f32,
    /// Each note's random draws start here.
    pub(super) seed: u32,
}

impl PrismEngine {
    /// Idle, in place: each tone written into the slot from `IDLE`, so
    /// no 2.6 KB engine is assembled on the stack first (the voice's
    /// trigger path, under the audio interrupt).
    pub fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        let engine = slot.as_mut_ptr();
        // SAFETY: a field of the slot's engine: no reference is made.
        let tones = unsafe { &raw mut (*engine).tones };
        // SAFETY: `tones` is the slot's own, aligned and unaliased while
        // `slot` is borrowed; `MaybeUninit` holds no claim it is written.
        let tones = unsafe { &mut *tones.cast::<[MaybeUninit<Tone>; TONES]>() };
        for tone in tones {
            tone.write(IDLE);
        }
        // SAFETY: as `tones`.
        let pitch = unsafe { &raw mut (*engine).pitch_st };
        // SAFETY: as `tones`.
        unsafe { &mut *pitch.cast::<MaybeUninit<f32>>() }.write(0.0);
        // SAFETY: as `tones`.
        let seed = unsafe { &raw mut (*engine).seed };
        // SAFETY: as `tones`.
        unsafe { &mut *seed.cast::<MaybeUninit<u32>>() }.write(SEED);
        // SAFETY: every field is written above.
        unsafe { slot.assume_init_mut() }
    }

    /// Each voice's notes draw their own randoms.
    pub fn seed(&mut self, voice: VoiceIdx) {
        let index = u32::try_from(voice.index()).unwrap_or(0);
        self.seed = SEED ^ index.wrapping_mul(0x9E37_79B9);
    }

    pub fn set_pitch(&mut self, semitones: f32) {
        self.pitch_st = semitones;
    }

    /// Starts every tone that is on and whose LOW..=HIGH holds `note`;
    /// closed, none.
    #[inline(never)]
    pub fn note_on(&mut self, note: u8, vel: f32, params: &ParamSnapshot) {
        #[cfg(feature = "bank2")]
        let _: Option<()> =
            crate::bank2::DOOR_CELL.with(|door| door.prism.note_on(self, note, vel, params));
        #[cfg(not(feature = "bank2"))]
        kern::note_on(self, note, vel, params);
    }

    /// Every tone releases; closed, none sounds to release.
    #[inline(never)]
    pub fn note_off(&mut self) {
        #[cfg(feature = "bank2")]
        let _: Option<()> = crate::bank2::DOOR_CELL.with(|door| door.prism.note_off(self));
        #[cfg(not(feature = "bank2"))]
        kern::note_off(self);
    }

    /// The next block; closed, silence, and every tone ends.
    #[inline(never)]
    pub fn render(&mut self, out: &mut [f32; BLOCK_SIZE], params: &ParamSnapshot) {
        #[cfg(feature = "bank2")]
        if crate::bank2::DOOR_CELL
            .with(|door| door.prism.render(self, out, params))
            .is_none()
        {
            out.fill(0.0);
            for tone in &mut self.tones {
                tone.stop();
            }
        }
        #[cfg(not(feature = "bank2"))]
        kern::render(self, out, params);
    }

    pub fn is_active(&self) -> bool {
        self.tones.iter().any(Tone::sounding)
    }

    /// How many of its tones sound.
    pub fn sounding_tones(&self) -> u8 {
        self.tones
            .iter()
            .fold(0, |count, tone| count + u8::from(tone.sounding()))
    }

    /// What the note bills now: its sounding tones, a strike's more.
    #[inline(never)]
    pub fn cost(&self) -> Cost {
        self.tones
            .iter()
            .filter(|tone| tone.sounding())
            .fold(PRISM_BASE, |bill, tone| bill + tone_cost(tone.strikes()))
    }

    /// What a note of `params` can bill at most: every tone that is on.
    #[inline(never)]
    pub fn sound_cost(params: &ParamSnapshot) -> Cost {
        params
            .prism()
            .tones
            .iter()
            .filter(|tone| tone.on)
            .fold(PRISM_BASE, |bill, tone| {
                bill + tone_cost(tone.wave.is_strike())
            })
    }
}

fn tone_cost(strikes: bool) -> Cost {
    if strikes {
        TONE_COST + STRIKE_COST
    } else {
        TONE_COST
    }
}

/// What bank 1 may call of PRISM: bank 2's with `bank2`.
#[repr(C)]
pub struct PrismDoor {
    note_on: fn(&mut PrismEngine, u8, f32, &ParamSnapshot),
    note_off: fn(&mut PrismEngine),
    render: fn(&mut PrismEngine, &mut [f32; BLOCK_SIZE], &ParamSnapshot),
}

impl PrismDoor {
    pub const DOOR: PrismDoor = PrismDoor {
        note_on: kern::note_on,
        note_off: kern::note_off,
        render: kern::render,
    };

    #[inline(always)]
    pub fn note_on(&self, engine: &mut PrismEngine, note: u8, vel: f32, params: &ParamSnapshot) {
        (self.note_on)(engine, note, vel, params)
    }

    #[inline(always)]
    pub fn note_off(&self, engine: &mut PrismEngine) {
        (self.note_off)(engine)
    }

    #[inline(always)]
    pub fn render(
        &self,
        engine: &mut PrismEngine,
        out: &mut [f32; BLOCK_SIZE],
        params: &ParamSnapshot,
    ) {
        (self.render)(engine, out, params)
    }
}
