// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{PadFilter, Places, ROUTES};
use crate::block::{ParamId, ParamSpec, find_spec};
use crate::params::FILTER_SPECS;

/// CUTOFF's, RES's and MORPH's specs (`PadFilter::IDS`): what a hit's
/// filter glides on.
pub(super) static FOLLOWED: [&ParamSpec; 3] = [
    filter_spec(PadFilter::IDS[3]),
    filter_spec(PadFilter::IDS[4]),
    filter_spec(PadFilter::IDS[5]),
];

const fn filter_spec(id: ParamId) -> &'static ParamSpec {
    match find_spec(&FILTER_SPECS, id) {
        Some(s) => s,
        None => panic!("a filter id"),
    }
}

impl Places {
    pub(super) const AMP: usize = 3;
    pub(super) const AMP_ENV: usize = 7;
    pub(super) const ENV: usize = 10;
    pub(super) const LFO: usize = 13;
    pub(super) const ROUTES: usize = 16;

    fn three(&self, at: usize) -> [f32; 3] {
        [self.0[at], self.0[at + 1], self.0[at + 2]]
    }

    /// One block toward `to` at the KNOB coefficient `k`, as a Part's
    /// knob glides; whether every place landed.
    pub fn ease(&mut self, to: &Places, k: f32) -> bool {
        let mut landed = true;
        for (v, t) in self.0.iter_mut().zip(to.0) {
            landed &= crate::dsp::knobs::glide_knob(v, t, k);
        }
        landed
    }

    /// The AMP envelope's A, H and D.
    pub fn amp_env(&self) -> [f32; 3] {
        self.three(Self::AMP_ENV)
    }

    /// The mod envelope's A, H and D.
    pub fn env(&self) -> [f32; 3] {
        self.three(Self::ENV)
    }

    /// LFO SPEED, DEPTH and PHASE.
    pub fn lfo(&self) -> [f32; 3] {
        self.three(Self::LFO)
    }

    /// Each route's a.
    pub fn amounts(&self) -> [f32; ROUTES] {
        core::array::from_fn(|i| self.0[Self::ROUTES + i])
    }
}
