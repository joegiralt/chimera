// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::f32::consts::TAU;

use super::bank::BURST_AT_C3;
use super::bowed::{BOW_GAIN, BOW_LOOPS, BOW_SPEED, BowHair, friction_slope, grip, lifted};
use super::chords::chord_of;
use super::ensemble::{Ensemble, rate_hz};
use super::loop_parts::{RELEASE_SAMPLES, Release};
use super::params::{Macros, ModalParams, bow_force};
use super::sympathetic::{SYMP_ENS_RATE, halo_reach};
use super::{Halo, ModalEngine, ModelSlot, SymPool, params};
use crate::dsp::glide::Glide;
use crate::dsp::note_to_freq;
use crate::hw::SAMPLE_RATE;

impl ModalEngine {
    /// `params.mode` must be the model this engine holds: a voice rebuilds
    /// its slot into another (`Voice::rebuild`, ADR 0051). Sympathetic
    /// reads its set from `pool`.
    pub fn note_on(
        &mut self,
        note: u8,
        velocity: u8,
        params: &ModalParams,
        sample_rate: u32,
        pool: &mut SymPool,
    ) {
        self.strike(note, velocity, params, (sample_rate, None), pool);
    }

    /// `note_on` on a sounding engine (private #254): what rings glides from the
    /// pitch it sounds to `note`'s, a one-pole of `tau` seconds in log
    /// pitch, and the strike adds to it, as a re-strike does, nothing
    /// cleared. The strings and SYMP's halo retune each block, BANK's modes
    /// move, and a bow keeps its lock correction. On an idle engine, or the
    /// note it sounds, a plain `note_on`.
    pub fn glide_on(
        &mut self,
        note: u8,
        velocity: u8,
        params: &ModalParams,
        (sample_rate, tau): (u32, f32),
        pool: &mut SymPool,
    ) {
        self.strike(note, velocity, params, (sample_rate, Some(tau)), pool);
    }

    /// What rings moved to `note` with no strike (a re-snap, spec § 5.2):
    /// it glides from the pitch it sounds, a one-pole of `tau` seconds in
    /// log pitch, its rings sized first for the glide's longest period, as a
    /// glide steal's are; nothing is plucked, cleared or eased. Idle, or on
    /// `note`, nothing moves.
    pub fn glide_to(&mut self, note: u8, (sample_rate, tau): (u32, f32), pool: &mut SymPool) {
        let freq = note_to_freq(note);
        let f = freq / sample_rate as f32;
        if !self.active || f == self.frequency {
            return;
        }
        let span = self.span(freq, sample_rate);
        self.slide = Glide::new(self.frequency * self.slide.value() / f, tau);
        self.slide.toward(1.0);
        self.frequency = f;
        self.fit(span, pool);
        // The strings follow the new frequency at the next block's retune,
        // even a glide that lands within it.
        self.tuned = 0.0;
    }

    fn strike(
        &mut self,
        note: u8,
        velocity: u8,
        params: &ModalParams,
        (sample_rate, glide): (u32, Option<f32>),
        pool: &mut SymPool,
    ) {
        debug_assert_eq!(params.mode, self.mode());
        let vel = velocity as f32 / 127.0;
        let freq = note_to_freq(note);
        let f = freq / sample_rate as f32;
        // The sounding note struck again: added to what rings, nothing
        // cleared (UAT, 2026-09-30); it glides on. BANK's
        // strike always adds.
        let restrike = self.active && f == self.frequency;
        let glides = self.active && !restrike && glide.is_some();
        let span = glides.then(|| self.span(freq, sample_rate));
        if let (true, Some(tau)) = (glides, glide) {
            self.slide = Glide::new(self.frequency * self.slide.value() / f, tau);
            self.slide.toward(1.0);
        } else if !restrike {
            self.slide.toward(1.0);
            self.slide.snap();
        }
        let restrike = restrike || glides;
        // A glide's pluck spans its longer line, the start's or the target's:
        // the line read on the way, whole, not a pulse in part of it.
        let line = span.map(|(_, hi)| hi as usize);
        self.frequency = f;
        if let Some(span) = span {
            self.fit(span, pool);
        }
        let freq = self.pitched(freq);
        self.tuned = self.ratio();
        let bank_freq = self.pitched(self.frequency);
        // A re-strike's macros ease on.
        if !restrike {
            self.macros = Macros::of(params);
        }
        let m = &self.macros;

        match &mut self.model {
            ModelSlot::Bank(bank) => {
                bank.resolution = params.modes.count();
                bank.compute_filters(m, bank_freq);
                bank.key = None;
                if !restrike {
                    bank.cos_osc.init(params::beta(m.pos, params::END));
                }
                let burst_ms = 2.0 + params.burst * 4.0;
                bank.burst_remaining = (burst_ms * sample_rate as f32 / 1000.0) as usize;
                // As loud a strike at every pitch: the modes' gain rises
                // with f0, so the burst falls with it, C3 as it was.
                bank.burst_amp =
                    vel * params.excite * BURST_AT_C3 / (bank_freq * sample_rate as f32);
                bank.burst_lp = 0.0;
            }
            ModelSlot::String(v) if restrike => v.restrike(vel * params.excite, params.color, line),
            ModelSlot::String(v) => {
                v.pluck(
                    (freq, sample_rate),
                    Some(m.structure),
                    vel * params.excite,
                    (
                        params.body,
                        ensemble(params, rate_hz(params.ens_rate), sample_rate),
                    ),
                    params.color,
                );
            }
            ModelSlot::Bowed(b) => {
                b.grip = grip(bow_force(params.force, vel), params.speed);
                // A re-strike sets the bow back on the string as it rings.
                if !restrike {
                    b.string.clear();
                    (b.hair, b.tone, b.back) = (BowHair::REST, 0.0, 0.0);
                    b.force = bow_force(params.force, vel);
                    (b.bow_vel, b.written) = (params.speed * BOW_SPEED, 0);
                }
                b.tune(freq, sample_rate);
                b.force_to = bow_force(params.force, vel);
                b.slope_to = friction_slope(params.force);
                if !restrike {
                    b.slope = b.slope_to;
                }
                b.lift = 0.0;
                b.vel_scale = 0.5 + 0.5 * vel;
                b.bowing = true;
                b.release = Release::HELD;
            }
            ModelSlot::Sympathetic(v) if restrike => {
                // The halo rings on, on its chord.
                v.main.restrike(vel * params.excite, params.color, line);
            }
            ModelSlot::Sympathetic(v) => {
                // STRUCTURE tunes the halo only: the main string is not stiff.
                let ens = ensemble(params, rate_hz(SYMP_ENS_RATE), sample_rate);
                v.main.pluck(
                    (freq, sample_rate),
                    None,
                    vel * params.excite,
                    (params.body, ens),
                    params.color,
                );
                if let Some(set) = pool.halo(&v.halo) {
                    set.note_on(sample_rate as f32 / freq, chord_of(m.structure), params);
                }
            }
        }

        if restrike {
            self.restruck = true;
        } else {
            self.shape_pending = true;
            self.dc.reset();
        }
        // Silence is judged against this strike's peak, and what still rings
        // under it: a soft re-strike or glide on a loud ring rings its own
        // T60.
        self.peak = 0.0;
        self.active = true;
        self.silence_counter = 0;
    }

    /// A glide from the pitch it sounds to `freq` Hz: its shortest and
    /// longest periods, samples, the start's and the target's.
    fn span(&self, freq: f32, sample_rate: u32) -> (f32, f32) {
        let now = self.frequency * sample_rate as f32 * self.slide.value();
        let period = |f: f32| sample_rate as f32 / (self.pitch * f);
        (period(now.max(freq)), period(now.min(freq)))
    }

    /// Every ring sized for a glide over main periods `(lo, hi)` samples
    /// (`KsString::fit`): a string's, a bow's half loop, and SYMP's main
    /// string and its halo (`halo_reach`).
    fn fit(&mut self, (lo, hi): (f32, f32), pool: &mut SymPool) {
        match &mut self.model {
            ModelSlot::Bank(_) => {}
            ModelSlot::String(v) => v.string.fit(hi),
            ModelSlot::Bowed(b) => b.string.fit(hi / BOW_LOOPS),
            ModelSlot::Sympathetic(m) => {
                m.main.string.fit(hi);
                if let Some(set) = pool.halo(&m.halo) {
                    for (k, p) in set.strings.iter_mut().zip(halo_reach(lo, hi)) {
                        k.fit(p);
                    }
                }
            }
        }
    }

    /// The bytes a strike of `note` writes to the lines when it adds to
    /// what rings, for the clear budget (spec § 4.8): none for a re-strike,
    /// `fit`'s growth for a glide (`glide`, STEAL GLIDE). `None`: the note
    /// starts fresh, `SymPool::note_on_clear`'s.
    pub fn strike_clear(
        &self,
        note: u8,
        glide: bool,
        sample_rate: u32,
        pool: &SymPool,
    ) -> Option<usize> {
        let freq = note_to_freq(note);
        if !self.active {
            return None;
        }
        if freq / sample_rate as f32 == self.frequency {
            return Some(0);
        }
        if !glide {
            return None;
        }
        let (lo, hi) = self.span(freq, sample_rate);
        Some(match &self.model {
            ModelSlot::Bank(_) => 0,
            ModelSlot::String(v) => v.string.fit_bytes(hi),
            ModelSlot::Bowed(b) => b.string.fit_bytes(hi / BOW_LOOPS),
            ModelSlot::Sympathetic(m) => {
                let halo = match &m.halo {
                    Halo::Full(l) => pool.sets[l.slot().index()]
                        .strings
                        .iter()
                        .zip(halo_reach(lo, hi))
                        .map(|(k, p)| k.fit_bytes(p))
                        .sum(),
                    Halo::Bare => 0,
                };
                m.main.string.fit_bytes(hi) + halo
            }
        })
    }

    /// Note-off stops the exciter; the resonator rings on DAMP (the
    /// UAT, 2026-09-30): a string and SYMP's halo ring until their
    /// T60 or a steal. Bowed's bow lifts, its loop ramping to DAMP's ring.
    /// Nothing scales a buffer (private #51).
    pub fn note_off(&mut self, _pool: &mut SymPool) {
        let f = self.pitched(self.frequency);
        if let ModelSlot::Bowed(b) = &mut self.model {
            b.lift = b.force / RELEASE_SAMPLES as f32;
            b.force_to = 0.0;
            b.bowing = false;
            // The free ring has no lock to lean against: its own period.
            b.grip = 0.0;
            b.tune(f * SAMPLE_RATE as f32, SAMPLE_RATE);
            let (_, ring) = lifted(&self.macros, (f * SAMPLE_RATE as f32, TAU * f));
            b.release.lift(BOW_GAIN, ring);
        }
    }
}

/// A note's ENS MIX and ensemble at `hz`: off at MIX 0.
fn ensemble(params: &ModalParams, hz: f32, sample_rate: u32) -> (f32, Ensemble) {
    if params.ens_mix <= 0.0 {
        return (0.0, Ensemble::default());
    }
    (
        params.ens_mix,
        Ensemble::new(params.ens_depth, hz, sample_rate),
    )
}
