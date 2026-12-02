// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::types::{Knob, KnobSet, Machine};
use super::spec;

/// A machine's knobs as `resolve` reads them: each through its law (`law`,
/// 0 where the machine has none) and as its raw 0..1 (`raw`, for a nested
/// second law). VARIETY's draw moves these between the laws and the
/// params (ADR 0372), so derived cells move with their knob.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnobReads {
    pub law: [f32; 8],
    pub raw: [f32; 8],
}

impl KnobReads {
    /// `knobs` on `machine`: every knob through its law, in one loop (one
    /// call to `Law::at` for every machine's reads).
    pub fn of(machine: Machine, knobs: &KnobSet) -> KnobReads {
        let laws = spec(machine);
        let mut reads = KnobReads {
            law: [0.0; 8],
            raw: [0.0; 8],
        };
        let slots = reads.law.iter_mut().zip(reads.raw.iter_mut());
        for ((law, raw), kn) in slots.zip(Knob::ALL) {
            *law = laws.knob(kn).map_or(0.0, |s| s.law.at(knobs.get(kn)));
            *raw = knobs.get(kn).unit().get();
        }
        reads
    }

    /// Knob `kn` through its law.
    pub fn law_of(&self, kn: Knob) -> f32 {
        slot(kn)
            .and_then(|at| self.law.get(at))
            .copied()
            .unwrap_or(0.0)
    }

    /// Knob `kn`'s raw 0..1.
    pub fn raw_of(&self, kn: Knob) -> f32 {
        slot(kn)
            .and_then(|at| self.raw.get(at))
            .copied()
            .unwrap_or(0.0)
    }

    /// Knob `kn` read as `law`, and as `raw` if a linear law follows it.
    pub fn set(&mut self, kn: Knob, law: f32, raw: Option<f32>) {
        let Some(at) = slot(kn) else {
            return;
        };
        if let Some(read) = self.law.get_mut(at) {
            *read = law;
        }
        if let (Some(read), Some(raw)) = (self.raw.get_mut(at), raw) {
            *read = raw;
        }
    }
}

/// `kn`'s place in the reads: `Knob::ALL`'s order.
fn slot(kn: Knob) -> Option<usize> {
    Knob::ALL.iter().position(|&each| each == kn)
}
