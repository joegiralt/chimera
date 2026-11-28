// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Layers, NO_LAYER, SEATS, shadowed};
use crate::midi_map::ctl::ControllerMap;
use crate::midi_map::{Binding, Feedback, MidiMap};
use crate::name::SoundName;
use crate::params::EngineType;

impl Layers {
    /// Part `i`'s seats.
    pub fn layer(&self, i: usize) -> &MidiMap {
        self.layers.get(i).unwrap_or(&NO_LAYER)
    }

    /// The maps listed, `None` before a listing. Inlined: MIDI MAP's
    /// keys and the editor's call it, in two bank-2 groups.
    #[inline(always)]
    pub fn listed(&self) -> Option<&[Option<SoundName>]> {
        self.listed
            .then(|| &self.list[..self.list.iter().take_while(|n| n.is_some()).count()])
    }

    /// Seat `k` of Part `i` taken or heard now.
    pub(crate) fn touch(&mut self, i: usize, k: usize) {
        self.tick = self.tick.wrapping_add(1);
        if let Some(s) = self.stamp.get_mut(i).and_then(|s| s.get_mut(k)) {
            *s = self.tick;
        }
    }

    /// Row `b` seated on Part `i`: a free seat, else of the seats resting
    /// (a bit a seat in `rests`) the one heard least recently. Its seat,
    /// `None` with none. Plain loops: no closure instance (ADR 0175).
    pub(crate) fn seat(&mut self, i: usize, b: Binding, rests: u16) -> Option<usize> {
        let tick = self.tick;
        let s = *self.stamp.get(i)?;
        let l = self.layers.get_mut(i)?;
        let k = if l.len() < SEATS && l.learn(b.input, b.target).is_ok() {
            l.len() - 1
        } else {
            let (mut best, mut age) = (None, 0u16);
            let mut k = 0;
            while k < l.len() {
                let a = tick.wrapping_sub(s[k]);
                if rests >> k & 1 != 0 && (best.is_none() || a > age) {
                    (best, age) = (Some(k), a);
                }
                k += 1;
            }
            best?
        };
        self.layers.get_mut(i)?.set(k, b);
        self.touch(i, k);
        Some(k)
    }
}

/// Part `p`'s seats as a map change leaves them: its ECHO rows first (an
/// echo needs a seat), then its rows in order, live on `engine` and not on
/// a control `own` holds, up to `SEATS`.
pub(super) fn seats_of(m: &ControllerMap, own: &MidiMap, engine: EngineType) -> MidiMap {
    let mut l = MidiMap::EMPTY;
    for echo in [true, false] {
        for b in m.rows() {
            if l.len() >= SEATS {
                return l;
            }
            if (b.feedback == Feedback::Value) == echo
                && b.target.live(engine)
                && !shadowed(own, &b)
                && l.learn(b.input, b.target).is_ok()
            {
                l.set(l.len() - 1, b);
            }
        }
    }
    l
}
