// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A NIMBLE hit's params as bank 1 builds them (ADR 0381): no law of its
//! own; bank 2 types them at the strike.

use super::super::types::{Knob, KnobSet, NimbleMachine, Transpose};

/// A NIMBLE machine's knobs as its laws read them (ADR 0381), each knob's
/// law value (VARIETY's moves in them): bank 2 types them at the strike.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NimbleReads([f32; 8]);

impl NimbleReads {
    pub const fn new(law: [f32; 8]) -> NimbleReads {
        NimbleReads(law)
    }

    /// Knob `kn` through its law.
    #[inline(always)]
    pub fn get(&self, kn: Knob) -> f32 {
        self.0.get(kn.index()).copied().unwrap_or_default()
    }

    #[inline(always)]
    pub fn set(&mut self, kn: Knob, read: f32) {
        if let Some(at) = self.0.get_mut(kn.index()) {
            *at = read;
        }
    }
}

/// A NIMBLE hit's params (ADR 0381): its machine, its knobs' reads (VARIETY
/// moved or not), the knobs as set (a live edit moves only the knobs it
/// changes) and its TONAL pitch. Built in bank 1 with no law of its own:
/// bank 2 works out the kernel's params from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NimbleParams {
    machine: NimbleMachine,
    reads: NimbleReads,
    knobs: KnobSet,
    pitch: Transpose,
}

impl NimbleParams {
    #[inline(always)]
    pub const fn new(machine: NimbleMachine, reads: NimbleReads, knobs: KnobSet) -> NimbleParams {
        NimbleParams {
            machine,
            reads,
            knobs,
            pitch: Transpose::ZERO,
        }
    }

    #[inline(always)]
    pub const fn machine(&self) -> NimbleMachine {
        self.machine
    }

    #[inline(always)]
    pub const fn reads(&self) -> &NimbleReads {
        &self.reads
    }

    #[inline(always)]
    pub const fn knobs(&self) -> &KnobSet {
        &self.knobs
    }

    /// Semitones from the pad's tuned PITCH (TONAL's note, ADR 0270).
    #[inline(always)]
    pub const fn pitch(&self) -> Transpose {
        self.pitch
    }

    /// Played `by` semitones from it (`KernelParams::transposed`).
    #[inline(always)]
    pub const fn at_pitch(self, by: Transpose) -> NimbleParams {
        NimbleParams { pitch: by, ..self }
    }
}
