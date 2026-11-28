// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::UiState;
use super::ramp::bin;
use super::{BINDS, CANON, NO_BIN, SLOTS, bind_at, bins_of, span_place, stored};
use crate::addr::{BlockRef, ParamAddr};
use crate::block::Motion;
use crate::dsp::clampf;
use crate::midi_map::{Mappable, Span};
use crate::project::PartId;
use chimera_hal::Ms;
use chimera_midi::take::Place;

impl UiState {
    /// Slot `j`'s target `a` on Part `p` to place `to` of span `s`: a
    /// continuous one heads there; a stepped one moves to its bin through
    /// the edit path. Inlined into both callers: their shared tail call
    /// would be outlined into bank 1 (ADR 0175).
    #[inline(always)]
    pub(super) fn cc_place(
        &mut self,
        p: PartId,
        j: usize,
        a: ParamAddr,
        s: Span,
        to: Place,
        now: Ms,
    ) {
        let (Some(spec), Some(was)) = (a.spec(), stored(&self.project, p, a)) else {
            return;
        };
        let i = p.index();
        match spec.motion() {
            Motion::Stepped(_) => {
                // One unit a step (`ParamSpec::stepped`, `choice`).
                let steps = bins_of(&self.project, a, spec);
                let at = (was - spec.min + 0.5) as u16;
                let last = &mut self.cc.part(i).bins[j];
                let cur = if *last == NO_BIN {
                    at
                } else {
                    u16::from(*last)
                };
                // A 7-bit value bins as ADR 0139's; a finer one by its MSB.
                let v = (to.get() >> 7) as u8;
                let to = bin(v, steps, s.min, s.max, cur).min(u16::from(NO_BIN) - 1);
                *last = to as u8;
                if to != cur {
                    self.cc_bin(p, j, a, to);
                }
            }
            Motion::Continuous(_) => {
                let r = &mut self.cc.part(i).ramps[j];
                // At rest, it starts from the stored value, wherever the
                // hand or the engine left it.
                if !r.moving() {
                    r.settle_at(spec.normalize(was));
                }
                // A Part's own LEVEL or PAN is no other Part's.
                if r.hear(to, span_place(s, to), now)
                    && !a.block.in_sound()
                    && a.block != BlockRef::Part
                {
                    self.cc_claim(p, a);
                }
            }
        }
    }

    /// A shared target (the master FX) heads where Part `p`'s message put
    /// it: every other Part's glide on it stops, so two never alternate
    /// (private #512). The last message wins.
    fn cc_claim(&mut self, p: PartId, a: ParamAddr) {
        for q in PartId::ALL {
            if q == p {
                continue;
            }
            // Plain loops, no `Option` combinator: a core instance would be
            // bank 1's (ADR 0175).
            // Its own rows and its controller map's layer rows, as
            // `cc_control` walks them (private #944).
            let map = &self.project.part(q).sound.map;
            let layer = *self.cc.ui().ctl.layer(q.index());
            let m = self.cc.part(q.index());
            for k in 0..BINDS {
                if let Some(e) = bind_at(map, &layer, k)
                    && e.target.addr() == a
                {
                    m.ramps[k].cancel(0.0);
                    m.pend[k] = NO_BIN;
                }
            }
            for k in 0..CANON {
                if let Some(t) = m.canon[k]
                    && t.addr() == a
                {
                    m.ramps[BINDS + k].cancel(0.0);
                    m.pend[BINDS + k] = NO_BIN;
                }
            }
        }
    }

    /// Part `p`'s waiting bins, as far as this pass has room.
    pub(super) fn cc_pending(&mut self, p: PartId) {
        let (i, engine) = (p.index(), self.project.part(p).sound.params.engine());
        for j in 0..SLOTS {
            let to = self.cc.part(i).pend[j];
            match self.cc_target(p, j) {
                Some(t) if to != NO_BIN && t.live(engine) => {
                    self.cc_bin(p, j, t.addr(), u16::from(to));
                }
                _ => {}
            }
        }
    }

    /// Slot `j`'s target on Part `p`: its map entry's, or a canonical one.
    #[inline(always)]
    pub(super) fn cc_target(&mut self, p: PartId, j: usize) -> Option<Mappable> {
        match j.checked_sub(BINDS) {
            None => {
                let own = &self.project.part(p).sound.map;
                bind_at(own, self.cc.ui().ctl.layer(p.index()), j).map(|e| e.target)
            }
            Some(k) => self.cc.part(p.index()).canon[k],
        }
    }

    /// Slot `j`'s stepped target `a` on Part `p` to bin `to` through the
    /// edit path, if this pass has room for its knob writes; else it waits
    /// for the next, as a ramp does.
    pub(super) fn cc_bin(&mut self, p: PartId, j: usize, a: ParamAddr, to: u16) {
        let i = p.index();
        self.cc.part(i).pend[j] = NO_BIN;
        let (Some(spec), Some(was)) = (a.spec(), stored(&self.project, p, a)) else {
            return;
        };
        let at = (was - spec.min + 0.5) as u16;
        let d = (i32::from(to) - i32::from(at)).clamp(-127, 127) as i8;
        if d == 0 {
            return;
        }
        let Some(cost) = self.cc_cost(p, a, spec.min + f32::from(to)) else {
            return;
        };
        if cost > self.cc.room[i] {
            self.cc.part(i).pend[j] = to as u8;
            return;
        }
        self.cc.room[i] -= cost;
        let moved = self.cc_nudge(p, a, d);
        self.cc.ui().stepped |= moved && p == self.active_part;
    }

    /// `a` on Part `p` moved `d` steps: an ORBIT ring's on the playing
    /// scene and its slot (ADR 0083), as its page's turn; the rest through
    /// the edit path. `true` when the value moved.
    fn cc_nudge(&mut self, p: PartId, a: ParamAddr, d: i8) -> bool {
        if !matches!(a.block, BlockRef::OrbitRing(_)) {
            return self.edit_addr(p, a, d, false);
        }
        let was = stored(&self.project, p, a);
        self.project.orbit_mut().turn(a, d, false);
        stored(&self.project, p, a) != was
    }

    /// Part `p`'s entries' detents heard and not yet turned: each entry's as
    /// one turn through the encoder's edit path (spec § 6.2), as far as
    /// this pass has room; the rest wait for the next.
    pub(super) fn cc_turns(&mut self, p: PartId) {
        let (i, engine) = (p.index(), self.project.part(p).sound.params.engine());
        for j in 0..BINDS {
            let d = self.cc.part(i).turns[j];
            if d == 0 {
                continue;
            }
            let Some(t) = self.cc_target(p, j).filter(|t| t.live(engine)) else {
                self.cc.part(i).turns[j] = 0;
                continue;
            };
            let a = t.addr();
            let d = d.clamp(-127, 127);
            let (Some(spec), Some(was)) = (a.spec(), stored(&self.project, p, a)) else {
                continue;
            };
            let to = clampf(was + f32::from(d), spec.min, spec.max);
            let Some(cost) = self.cc_cost(p, a, to) else {
                self.cc.part(i).turns[j] = 0;
                continue;
            };
            if cost > self.cc.room[i] {
                continue;
            }
            self.cc.room[i] -= cost;
            self.cc.part(i).turns[j] -= d;
            let moved = self.cc_nudge(p, a, d as i8);
            self.cc.ui().stepped |= moved && p == self.active_part;
        }
    }
}
