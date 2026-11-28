// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{AlgoEngine, AlgoLive, NoiseLaw, Swap, level_gains, patch_gains};
use crate::dsp::algo::env::{EnvCoefs, OpEnv};
use crate::dsp::algo::formant::Skirt;
use crate::dsp::algo::kinds::OpKind;
use crate::dsp::algo::math::exp2;
use crate::dsp::algo::morph::{Morph, carrier_norm};
use crate::dsp::algo::noise::res_mix;
use crate::dsp::algo::params::AlgoParams;
use crate::dsp::algo::plan::OPS;
use crate::dsp::algo::vowel::{VowelSlot, resolve_slots};
use crate::dsp::glide::Glide;
use crate::{MidiNote, Velocity};

impl AlgoEngine {
    /// A silent voice starts clean from the patch; a sounding one keeps its
    /// plan, gains and mips, and `render` moves them without a step. An
    /// idle operator is silent, so it takes its wave, gain and mip at once.
    pub fn note_on(
        &mut self,
        note: MidiNote,
        velocity: Velocity,
        p: &AlgoParams,
        sample_rate: u32,
    ) {
        let live = AlgoLive::from_params(p);
        let sr = sample_rate as f32;
        // A new note is at its pitch; the one sounding, struck again, glides on.
        if !(self.active && note == self.note) {
            self.slide.toward(1.0);
            self.slide.snap();
        }
        self.note = note;
        self.velocity = velocity.unit();
        self.ramp_from = None;
        let m = Morph::from_param(live.morph);
        let level = level_gains(&live);
        if !self.active {
            self.adopt_alg(p);
            self.swap = Swap::Idle;
            self.env = [OpEnv::IDLE; OPS];
            self.morph = m.get();
            self.norm = carrier_norm(&self.plan, m, &patch_gains(&live));
        }
        let cycles = self.cycles(p, sr);
        let vslot = core::array::from_fn(|i| {
            VowelSlot::from_code(p.ops[i].vslot).unwrap_or(VowelSlot::Off)
        });
        let slots = resolve_slots(&p.kinds(), vslot);
        // Slots, KEY, SKIRT, kinds and plan may all have moved: every law
        // is taken afresh.
        (self.law_key, self.noise) = (None, [NoiseLaw::STALE; OPS]);
        let mut idle = [false; OPS];
        for i in 0..OPS {
            self.rates[i] = p.ops[i].rates();
            let o = &p.ops[i];
            let l = &mut self.latch[i];
            (l.slot, l.key, l.mix) = (slots[i], f32::from(o.key), res_mix(o.res));
            if self.env[i].is_idle() {
                idle[i] = true;
                l.skirt = Skirt::from_code(o.skirt);
                self.kernel.reset(i, p.kinds().get(i));
                self.kinds[i] = p.kinds().get(i);
                if let OpKind::Table(_) = self.kinds[i] {
                    self.mip[i] = self.mip_target(p, &live, cycles, sr, m, &level, i)
                }
            }
            self.env[i].note_on(EnvCoefs::new(self.rates[i], note, sr));
        }
        // Every kind set first: a formant's PM depth reads its sources'.
        self.formant_blocks(p, &live, cycles, sr);
        let idle = (0..OPS).fold(0u8, |m, i| m | u8::from(idle[i]) << i);
        self.seed_ramps(&live, sr, idle);
        for i in (0..OPS).filter(|&i| idle & (1 << i) != 0) {
            self.gain[i] = self.target_gain(&live, i, sr);
        }
        self.active = true;
        self.held = true;
    }

    /// `note_on` on a sounding voice (private #254): its operators glide from the
    /// pitch they sound to the new note's, a one-pole of `tau` seconds in
    /// log pitch, the classic portamento; the envelopes strike as a CUT.
    /// On an idle voice, or the note it sounds, a plain `note_on`.
    pub fn glide_on(
        &mut self,
        note: MidiNote,
        velocity: Velocity,
        p: &AlgoParams,
        sample_rate: u32,
        tau: f32,
    ) {
        let sr = sample_rate as f32;
        let from = (self.active && note != self.note).then(|| self.cycles(p, sr));
        self.note_on(note, velocity, p, sample_rate);
        if let Some(from) = from {
            self.slide = Glide::new(from / self.cycles(p, sr), tau);
            self.slide.toward(1.0);
        }
    }

    /// A sounding note moved to `note` with no strike (a re-snap, spec
    /// § 5.2): its operators glide there from the pitch they sound, as a
    /// glide steal's do, and the envelopes run on. Idle, or on `note`,
    /// nothing moves.
    pub fn glide_to(&mut self, note: MidiNote, tau: f32) {
        if !self.active || note == self.note {
            return;
        }
        let from = exp2((self.note.get() as f32 - note.get() as f32) / 12.0) * self.slide.value();
        self.note = note;
        self.slide = Glide::new(from, tau);
        self.slide.toward(1.0);
    }

    /// The glide steal's ratio now, 1 at rest.
    pub fn slide(&self) -> f32 {
        self.slide.value()
    }

    /// The voice's pitch offset in semitones, for the next `note_on` or
    /// `render`: every operator's frequency, stepped per block as the note is.
    pub fn set_pitch(&mut self, semitones: f32) {
        self.pitch = semitones;
    }

    pub fn note_off(&mut self) {
        self.held = false;
        for e in &mut self.env {
            e.note_off();
        }
    }
}
