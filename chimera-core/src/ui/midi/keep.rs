// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::UiState;
use super::super::part_page::Edit;
use super::ramp::budget;
use super::{BINDS, CANON, NO_BIN, SLOTS, bind_at, knob};
use crate::addr::ParamAddr;
use crate::midi_map::Mappable;
use crate::project::PartId;
#[cfg(feature = "midi-map")]
use crate::project::{SoundStatus, sound_status};

impl UiState {
    /// KEEP MAP's part of `cc_reset_on_load`: after a load (`moved`), the
    /// kept rows back; else the rows as they are now kept. Out of line, so
    /// `hear_in` keeps its shape (the outliner's fragments of it land in
    /// bank 1, ADR 0175).
    #[cfg(feature = "midi-map")]
    #[inline(never)]
    pub(super) fn cc_keep(&mut self, p: PartId, moved: bool) {
        let i = p.index();
        let m = self.cc.part(i);
        if m.keep && moved {
            // SAFETY: written with `keep` set (`keep_map`), and on every
            // pass since.
            let kept = unsafe { m.kept.assume_init() };
            // Only a load that landed Clean is marked: an edited Sound
            // (a program change's recall copy) keeps its `*` and its
            // prompt.
            let x = self.project.part(p);
            let clean = sound_status(x, self.project.pool()) == SoundStatus::Clean;
            self.set_map(p, kept);
            self.project.set_map_kept(p, clean);
        } else if m.keep {
            let map = self.project.part(p).sound.map;
            self.cc.part(i).kept.write(map);
        } else if self.project.map_kept(p) {
            self.project.set_map_kept(p, false);
        }
    }

    /// MIX + PLUS on MIDI MAP's row 0: KEEP MAP on or off for Part `p`, its
    /// rows now the ones kept (ADR 0253). Inlined: the page's keys and the
    /// editor's (`ed_cue`) call it, in two bank-2 groups.
    #[cfg(feature = "midi-map")]
    #[inline(always)]
    pub(in crate::ui) fn keep_map(&mut self, p: PartId) {
        let map = self.project.part(p).sound.map;
        let m = self.cc.part(p.index());
        m.keep = !m.keep;
        m.kept.write(map);
    }

    /// Whether Part `p` keeps its map; before the door first ran, no.
    #[cfg(feature = "midi-map")]
    #[inline(always)]
    pub(in crate::ui) fn keeps_map(&self, p: PartId) -> bool {
        self.cc.built().is_some_and(|m| m.parts[p.index()].keep)
    }

    /// Part `p`'s moving ramps, `elapsed` ms on: every non-knob one, and
    /// round-robin as many knobs as the pass has room for. The rest keep
    /// their ramp and go first next pass.
    pub(super) fn cc_step(&mut self, p: PartId, elapsed: u32) {
        let i = p.index();
        let engine = self.project.part(p).sound.params.engine();
        let mut targets = [None; SLOTS];
        let (mut due, mut own) = ([false; SLOTS], [false; SLOTS]);
        for (j, slot) in targets.iter_mut().enumerate() {
            if !self.cc.part(i).ramps[j].moving() {
                continue;
            }
            let Some(t) = self.cc_target(p, j).filter(|t| t.live(engine)) else {
                // Its engine left: a message after the return starts afresh.
                self.cc.part(i).ramps[j].cancel(0.0);
                continue;
            };
            *slot = Some(t.addr());
            if knob(t.addr()) {
                due[j] = true;
            } else {
                own[j] = true;
            }
        }
        let room = self.cc.room[i];
        let m = self.cc.part(i);
        let mut cursor = usize::from(m.cursor);
        let pick = budget(&due, &mut cursor, usize::from(room));
        m.cursor = cursor as u8;
        self.cc.room[i] -= pick.iter().filter(|&&b| b).count() as u8;
        for (j, a) in targets.into_iter().enumerate() {
            let Some(a) = a.filter(|_| pick[j] || own[j]) else {
                continue;
            };
            if let (Some(place), Some(spec)) = (self.cc.part(i).ramps[j].step(elapsed), a.spec()) {
                // The top lands on `max` itself, not its exp2 round trip.
                let v = if place >= 1.0 {
                    spec.max
                } else {
                    spec.denormalize(place)
                };
                self.edit_in(p, a, Edit::To(v));
            }
        }
    }

    /// The hand wins: a turn of `a` on Part `p` stops its ramps and drops
    /// its waiting bins, detents and canonical place, nothing heard moves it this pass, and
    /// its next message starts from the turned value, its next bin from the
    /// stored one. The door's `hand`.
    pub(crate) fn hand_in(&mut self, p: PartId, a: ParamAddr) {
        self.cc.fresh();
        // PARAM OUT only where something is sent: the bench is deaf.
        #[cfg(feature = "midi-map")]
        self.cc.ui().param_out.turned(p, a);
        let i = p.index();
        let map = self.project.part(p).sound.map;
        let layer = *self.cc.ui().ctl.layer(i);
        let m = self.cc.part(i);
        let mut canon = m
            .canon
            .iter()
            .position(|c| c.is_some_and(|c| c.addr() == a));
        // In no slot: a free one holds it as the hand's, so a canonical
        // NRPN later in the pass is refused too. With none free, such an
        // NRPN waits for a slot (`Seat::Wait`) and lands after the turn.
        if canon.is_none()
            && let Some(t) = Mappable::new(a)
            && let Some(k) = (0..CANON).find(|&k| m.rests(k))
        {
            m.canon[k] = Some(t);
            canon = Some(k);
        }
        let bound =
            (0..BINDS).filter(|&j| bind_at(&map, &layer, j).is_some_and(|e| e.target.addr() == a));
        for j in bound.chain(canon.map(|k| BINDS + k)) {
            m.ramps[j].cancel(0.0);
            m.bins[j] = NO_BIN;
            m.pend[j] = NO_BIN;
            m.handed |= 1 << j;
            if j < BINDS {
                m.turns[j] = 0;
                m.rt[j].unwait();
            }
        }
        m.unwait_addr(a);
    }
}
