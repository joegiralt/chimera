// Copyright 2014-2015 Emilie Gillet (Mutable Instruments Rings, MIT; notice: see dsp/modal/mod.rs)
// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later AND MIT

use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use chimera_hal::BLOCK_SIZE;

use super::ModalBank;
use super::params::Macros;
use super::rings::{CosineOsc, Svf, stiffness_from_structure};
#[cfg(test)]
use super::tests;
use crate::dsp::{fast_tanh, xorshift_noise};

impl ModalBank {
    pub(super) fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        let p = slot.as_mut_ptr();
        // SAFETY: `p` is valid and unaliased; every field (the largest,
        // `filters`, is 960 B) is written once by value, before
        // `assume_init_mut`.
        unsafe {
            addr_of_mut!((*p).filters).write(core::array::from_fn(|_| Svf::new()));
            addr_of_mut!((*p).cos_osc).write(CosineOsc::new());
            addr_of_mut!((*p).resolution).write(0);
            addr_of_mut!((*p).sounding).write(0);
            addr_of_mut!((*p).burst_remaining).write(0);
            addr_of_mut!((*p).burst_amp).write(0.0);
            addr_of_mut!((*p).noise_state).write(0x1234_5678);
            addr_of_mut!((*p).burst_lp).write(0.0);
            addr_of_mut!((*p).key).write(None);
            slot.assume_init_mut()
        }
    }

    /// The burst's next sample, 0 once it is spent.
    #[inline(always)]
    fn excite(&mut self) -> f32 {
        if self.burst_remaining > 0 {
            self.burst_remaining -= 1;
            let env = (self.burst_remaining as f32 / 200.0).min(1.0);
            let raw = xorshift_noise(&mut self.noise_state) * self.burst_amp * env;
            self.burst_lp += 0.4 * (raw - self.burst_lp);
            self.burst_lp
        } else {
            0.0
        }
    }

    /// Configure filters — called every render block (not just note_on).
    /// Matches Rings' ComputeFilters().
    pub(super) fn compute_filters(&mut self, m: &Macros, frequency: f32) {
        #[cfg(test)]
        tests::FILTER_SETS.with(|n| n.set(n.get() + 1));
        let num = self.resolution;

        // Q from DAMP (Rings-style range).
        // At partial_freq=0.003 (130Hz): mode_q = 1 + 0.003 * q
        //   damp=0:   q=500,    mode_q=2.5  (short ping)
        //   damp=0.5: q=50000,  mode_q=151  (nice ring)
        //   damp=1:   q=500000, mode_q=1501 (long sustain)
        let mut q = 500.0 * libm::powf(10.0, m.damp * 3.0); // 500..500,000

        let structure = m.structure;
        let mut stiffness = stiffness_from_structure(structure);

        // Brightness → q_loss per mode (Rings formula)
        let bright_atten = {
            let x = 1.0 - structure;
            let x2 = x * x;
            x2 * x2 * x2 * x2
        };
        let brightness = m.bright * (1.0 - 0.2 * bright_atten);
        let mut q_loss = brightness * (2.0 - brightness) * 0.85 + 0.15;
        let q_loss_damping_rate = structure * (2.0 - structure) * 0.1;

        let mut harmonic = frequency;
        let mut stretch_factor = 1.0_f32;

        let mut sounding = num;
        for (i, filter) in self.filters.iter_mut().take(num).enumerate() {
            let partial_freq = harmonic * stretch_factor;
            if partial_freq >= 0.49 {
                sounding = i;
                break;
            }

            // Per-mode Q (Rings: 1.0 + partial_freq * q)
            let mode_q = 1.0 + partial_freq * q;
            filter.set(partial_freq, mode_q);

            // Accumulate stiffness with decay for negative values
            stretch_factor += stiffness;
            if stretch_factor < 0.1 {
                stretch_factor = 0.1;
            } // never go negative
            if stiffness < 0.0 {
                stiffness *= 0.93;
            } // decay negative stiffness

            // Q decays across modes (Rings: q *= q_loss)
            q *= q_loss;
            q_loss += q_loss_damping_rate * (1.0 - q_loss);

            harmonic += frequency;
        }
        // Dropped modes go silent: one that returns as STRUCTURE falls restarts from rest.
        for f in &mut self.filters[sounding..self.sounding.max(sounding)] {
            f.reset();
        }
        self.sounding = sounding;
    }
}

/// The bank's block. With POS still its weights hold all block, so each
/// pair of modes runs the whole block with its state in registers (private #793);
/// gliding, a sample at a time. Both sum the same products in the same
/// order: bit for bit the same.
pub(super) fn render_modal(bank: &mut ModalBank, output: &mut [f32; BLOCK_SIZE]) {
    if bank.cos_osc.gliding() {
        render_modal_gliding(bank, output);
        return;
    }
    // The burst doesn't hear the modes: all of it first.
    let mut input = [0.0_f32; BLOCK_SIZE];
    for x in input.iter_mut() {
        *x = bank.excite();
    }
    let num = bank.sounding;
    // Still, `start` moves nothing: one sample's weights are every sample's.
    let mut w = bank.cos_osc.start();
    let mut odd = [0.0_f32; BLOCK_SIZE];
    let mut even = [0.0_f32; BLOCK_SIZE];
    let (pairs, rest) = bank.filters[..num].as_chunks_mut::<2>();
    for pair in pairs {
        let (w0, w1) = (w.next(), w.next());
        let (mut a, mut b) = (pair[0], pair[1]);
        for ((x, o), e) in input.iter().zip(&mut odd).zip(&mut even) {
            *o += w0 * a.process_bp(*x);
            *e += w1 * b.process_bp(*x);
        }
        (pair[0], pair[1]) = (a, b);
    }
    if let [last] = rest {
        let w0 = w.next();
        let mut a = *last;
        for (x, o) in input.iter().zip(&mut odd) {
            *o += w0 * a.process_bp(*x);
        }
        *last = a;
    }
    for ((s, o), e) in output.iter_mut().zip(&odd).zip(&even) {
        *s = fast_tanh(o + e) * 0.5;
    }
}

/// A gliding POS's block: the weights step every sample.
fn render_modal_gliding(bank: &mut ModalBank, output: &mut [f32; BLOCK_SIZE]) {
    let num = bank.sounding;
    for s in output.iter_mut() {
        // Rings scales external audio input by 0.125. Our internal exciter
        // is already at the right level — no additional scaling needed.
        let input = bank.excite();

        let mut odd = 0.0_f32;
        let mut even = 0.0_f32;
        let mut w = bank.cos_osc.start();

        // One slice: no bounds check a mode.
        let (pairs, rest) = bank.filters[..num].as_chunks_mut::<2>();
        for pair in pairs {
            odd += w.next() * pair[0].process_bp(input);
            even += w.next() * pair[1].process_bp(input);
        }
        if let [last] = rest {
            odd += w.next() * last.process_bp(input);
        }

        // Sum to mono and soft-limit, a quarter of Rings' 2× out: the
        // voice's filter after it stays under its knee (`out_gain` makes up).
        // stmlib's rational clip, not `tanhf` (ADR 0097): the same slope
        // and ceiling, 44 instructions and a divide a sample fewer.
        *s = fast_tanh(odd + even) * 0.5;
    }
}

/// C3, Hz: the bank's burst level there is EXCITE's, and falls as 1/f0.
pub(super) const BURST_AT_C3: f32 = 130.81;
