// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::BLOCK_SIZE;

use super::bank::render_modal;
use super::bowed::{BOW_SPEED, friction_slope, render_bowed};
use super::chords::chord_of;
use super::loop_parts::{ring, shaped};
use super::params::{Macros, ModalParams, t60};
use super::string::{KsRenderParams, StringVoice, lp_coeff};
use super::sympathetic::render_sympathetic;
use super::{FiltersKey, ModalEngine, ModelSlot, SymPool, params, through};

impl ModalEngine {
    /// The strings follow a changed pitch ratio or a steal's glide (a divide per string,
    /// `ModalEngine::PITCH`), STRING's dispersion a moved STRUCTURE
    /// (gliding, `StringVoice::tune`), and SYMP's halo `chord`, the
    /// un-eased STRUCTURE's (gliding, `SympatheticSet::retune`). A note's
    /// first block (`snap`) snaps both.
    fn retune(
        &mut self,
        sample_rate: u32,
        pool: &mut SymPool,
        (moved, chord, snap): (bool, usize, bool),
    ) {
        let ratio = self.ratio();
        let pitched = ratio != self.tuned;
        self.tuned = ratio;
        let freq = self.pitched(self.frequency * sample_rate as f32);
        let structure = self.macros.structure;
        match &mut self.model {
            ModelSlot::Bank(_) => {}
            ModelSlot::String(v) if pitched || moved || v.gliding(structure) => {
                v.tune(freq, sample_rate, structure, snap)
            }
            ModelSlot::String(_) => {}
            ModelSlot::Bowed(b) if pitched => b.tune(freq, sample_rate),
            ModelSlot::Bowed(_) => {}
            ModelSlot::Sympathetic(m) => {
                if pitched {
                    m.main.tune(freq, sample_rate, 0.0, false);
                }
                if let Some(set) = pool.halo(&m.halo) {
                    set.retune(sample_rate as f32 / freq, chord, (pitched, snap));
                }
            }
        }
    }

    /// One block, through the door (ADR 0215): `kern::render`, bank 2's.
    /// With the door closed the voice is silent and ends.
    pub fn render(
        &mut self,
        output: &mut [f32; BLOCK_SIZE],
        params: &ModalParams,
        sample_rate: u32,
        pool: &mut SymPool,
    ) {
        if !self.active {
            for s in output.iter_mut() {
                *s = 0.0;
            }
            return;
        }
        if through(|d| (d.render)(self, output, params, sample_rate, pool)).is_none() {
            output.fill(0.0);
            self.active = false;
        }
    }

    /// An active voice's block: the macros, the model and its lifetime.
    #[inline(always)]
    pub(super) fn block(
        &mut self,
        output: &mut [f32; BLOCK_SIZE],
        params: &ModalParams,
        sample_rate: u32,
        pool: &mut SymPool,
    ) {
        let mut max_level = 0.0_f32;
        self.slide.tick();

        // A note's first block takes its modulated macros whole: nothing
        // sounds yet. Then they ease.
        let (was, to) = (self.macros, Macros::of(params));
        let first = core::mem::take(&mut self.shape_pending);
        if first {
            self.macros = to;
            // A route moved the pitch off the note-on's: plucked again at
            // the routed length, before any retune (private #233).
            if self.ratio() != self.tuned {
                let f = self.pitched(self.frequency) * sample_rate as f32;
                match &mut self.model {
                    ModelSlot::String(s) => s.repluck(f, sample_rate),
                    ModelSlot::Sympathetic(v) => v.main.repluck(f, sample_rate),
                    ModelSlot::Bank(_) | ModelSlot::Bowed(_) => {}
                }
            }
            // Before any retune: the pluck is the note-on's length.
            match &mut self.model {
                ModelSlot::String(s) => s.shape(to.pos),
                ModelSlot::Sympathetic(v) => v.main.shape(to.pos),
                ModelSlot::Bank(_) | ModelSlot::Bowed(_) => {}
            }
        } else {
            self.macros.ease(&to);
            if core::mem::take(&mut self.restruck) {
                let pos = self.macros.pos;
                match &mut self.model {
                    ModelSlot::String(s) => s.shape(pos),
                    ModelSlot::Sympathetic(v) => v.main.shape(pos),
                    ModelSlot::Bank(_) | ModelSlot::Bowed(_) => {}
                }
            }
        }
        let m = self.macros;

        let bank_freq = self.pitched(self.frequency);
        // The strings' f0 in Hz, for their loop gains.
        let f0 = bank_freq * sample_rate as f32;
        let w0 = core::f32::consts::TAU * bank_freq;
        // The chord steps on the un-eased STRUCTURE: its glide is the easing.
        let chord = chord_of(to.structure);
        self.retune(
            sample_rate,
            pool,
            (m.structure != was.structure, chord, first),
        );

        // What a live knob turned under the note may hide of it: a held
        // note never ends for a dip (ADR 0360). Nothing, unturned.
        let (mut span, mut hidden) = (1.0_f32, 0.0_f32);
        // Whether the model is still exciting itself: silent or not, the
        // note sounds on.
        let exciting = match &mut self.model {
            ModelSlot::Bank(bank) => {
                // Recompute filters every block (Rings does this — allows
                // live parameter changes), unless nothing they read moved:
                // a pure function of the key, so skipping it is exact.
                let key = Some(FiltersKey::of(bank, &m, bank_freq));
                if key != bank.key {
                    bank.compute_filters(&m, bank_freq);
                    bank.key = key;
                }
                // POS glides its weights over the block; a note's first takes it whole.
                let place = params::beta(m.pos, params::END);
                if first {
                    bank.cos_osc.init(place);
                } else {
                    bank.cos_osc.glide(place, BLOCK_SIZE as u32);
                }
                render_modal(bank, output);
                bank.burst_remaining > 0
            }
            ModelSlot::String(v) => {
                v.set_ensemble();
                render_string(v, output, &m, (f0, w0), params.body);
                span = v.quiet_span();
                false
            }
            ModelSlot::Bowed(b) => {
                // FORCE and SPEED are live while bowed, as the macros are.
                if b.bowing {
                    b.force_to = params.force * b.vel_scale;
                    b.slope_to = friction_slope(params.force);
                }
                render_bowed(b, output, &m, (f0, w0, params.speed * BOW_SPEED));
                // Never freed while bowed, however low its note (private #206).
                b.force > 0.0
            }
            ModelSlot::Sympathetic(v) => {
                let v = &mut **v;
                v.main.set_ensemble();
                let set = pool.halo(&v.halo);
                hidden = render_sympathetic(&mut v.main, set, output, (&m, params), (f0, w0));
                span = v.main.quiet_span();
                false
            }
        };
        // Every model's DC stops here, BANK's clip's too; silence is judged
        // on what is heard, after the blocker.
        for s in output.iter_mut() {
            *s = self.dc.process(*s);
            max_level = max_level.max(libm::fabsf(*s));
        }

        self.peak = self.peak.max(max_level);
        // Silent 60 dB under the note's peak, as DAMP's T60 counts: a quiet
        // high note rings as long as a loud low one. Never under
        // `SILENT_FLOOR`.
        let judged = (max_level * span).max(hidden);
        if judged <= (self.peak * SILENT_REL).max(SILENT_FLOOR) && !exciting {
            self.silence_counter += 1;
            if self.silence_counter > 10 {
                self.active = false;
            }
        } else {
            self.silence_counter = 0;
        }
    }
}

/// A note is silent this far under its peak: −60 dB, DAMP's T60.
const SILENT_REL: f32 = 0.001;
/// And under this whatever its peak: −120 dB.
const SILENT_FLOOR: f32 = 1e-6;

fn render_string(
    v: &mut StringVoice,
    output: &mut [f32; BLOCK_SIZE],
    m: &Macros,
    f0: (f32, f32),
    body: f32,
) {
    let loop_params = v.damping.main_string(m, f0);
    v.render(&loop_params, output);
    v.colour(output, body);
}

/// The block's STRING or SYMP main string at `f0` Hz, `w` rad/sample:
/// its low-pass and gain. The fundamental
/// rings DAMP's T60 at every pitch (`damped`). `Damping::main_string`
/// plays it.
#[cfg(test)]
pub(super) fn main_string(m: &Macros, f0: (f32, f32)) -> KsRenderParams {
    let (lp, gain) = super::loop_parts::damped(t60(m.damp), f0, lp_coeff(m.bright));
    KsRenderParams { lp, gain }
}

/// The main string's ring (`ring`) at the DAMP and pitch it was taken
/// at: `t60`'s `powf` and the ring's `expf`, which a held note asks again
/// unchanged every block, run once for them (ADR 0368). BRIGHT's share
/// and make-up are worked every block, as before.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Damping {
    /// DAMP's, f0's and w's bits as taken; none before `held`.
    key: [u32; 3],
    held: bool,
    ring: (f32, f32),
}

impl Damping {
    pub(super) const NONE: Self = Self {
        key: [0; 3],
        held: false,
        ring: (0.0, 0.0),
    };

    /// `main_string`'s, bit for bit: the ring taken again whenever DAMP,
    /// f0 or w is another float. Inlined: out of line it lands in bank 1,
    /// not in `modal::kern` (ADR 0215).
    #[inline(always)]
    pub(super) fn main_string(&mut self, macros: &Macros, f0: (f32, f32)) -> KsRenderParams {
        let key = [macros.damp.to_bits(), f0.0.to_bits(), f0.1.to_bits()];
        // Three words' differences in one test: `==` on the arrays is a
        // `memcmp` call.
        let moved = (key[0] ^ self.key[0]) | (key[1] ^ self.key[1]) | (key[2] ^ self.key[2]);
        if moved != 0 || !self.held {
            self.ring = ring(t60(macros.damp), f0);
            (self.key, self.held) = (key, true);
        }
        let (lp, gain) = shaped(self.ring, lp_coeff(macros.bright));
        KsRenderParams { lp, gain }
    }
}
