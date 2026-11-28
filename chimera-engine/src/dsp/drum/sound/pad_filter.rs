// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::types::Hz;
use super::PadFilter;
use crate::block::ParamId;
use crate::dsp::Unit;
use crate::dsp::filter::{FilterKind, FilterMode, K2040Voice};
use crate::params::FilterParams;

impl PadFilter {
    /// The `FilterParams` ids a pad holds: KIND, MODE, VOICE, CUTOFF,
    /// RESONANCE, MORPH.
    pub const IDS: [ParamId; 6] = [
        FilterParams::KIND,
        FilterParams::MODE,
        FilterParams::VOICE,
        FilterParams::CUTOFF,
        FilterParams::RESONANCE,
        FilterParams::MORPH,
    ];

    /// The pad's cells of `f`.
    pub fn of(f: &FilterParams) -> PadFilter {
        PadFilter {
            kind: f.kind(),
            mode: f.mode(),
            voice: f.voice,
            cutoff: Hz::new(f.cutoff),
            resonance: Unit::new(f.resonance),
            morph: Unit::new(f.morph),
        }
    }

    /// Lays the pad's cells over `f`; the rest of `f` stays.
    pub fn apply(&self, f: &mut FilterParams) {
        f.set_kind_raw(self.kind);
        f.set_mode(self.mode);
        f.voice = self.voice;
        f.cutoff = self.cutoff.get();
        f.resonance = self.resonance.get();
        f.morph = self.morph.get();
    }

    pub const fn kind(&self) -> FilterKind {
        self.kind
    }

    pub const fn mode(&self) -> FilterMode {
        self.mode
    }

    pub const fn voice(&self) -> K2040Voice {
        self.voice
    }

    pub const fn cutoff(&self) -> Hz {
        self.cutoff
    }

    pub const fn resonance(&self) -> Unit {
        self.resonance
    }

    pub const fn morph(&self) -> Unit {
        self.morph
    }

    /// KIND, MODE kept if the kind has it (`FilterParams::set_kind`'s rule).
    pub fn set_kind(&mut self, k: FilterKind) {
        self.kind = k;
        if !k.modes().contains(&self.mode) {
            self.mode = k.default_mode();
        }
    }

    /// Sets `m` if the kind has it; returns whether it did.
    pub fn set_mode(&mut self, m: FilterMode) -> bool {
        let ok = self.kind.modes().contains(&m);
        if ok {
            self.mode = m;
        }
        ok
    }

    pub fn set_voice(&mut self, v: K2040Voice) {
        self.voice = v;
    }

    pub fn set_cutoff(&mut self, c: Hz) {
        self.cutoff = c;
    }

    pub fn set_resonance(&mut self, r: Unit) {
        self.resonance = r;
    }

    pub fn set_morph(&mut self, m: Unit) {
        self.morph = m;
    }
}
