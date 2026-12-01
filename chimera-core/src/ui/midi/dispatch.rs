// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::UiState;
use super::super::part_page::Edit;
#[cfg(feature = "midi-map")]
use super::layer;
use super::part_midi::Seat;
use super::resolve::{Action, resolve};
use super::{
    BEND, BINDS, NO_BIN, RPN0, RPN6, WAIT, bind_at, bins_of, echo, knob, semis, span_of, stored,
};
use crate::addr::Blocks;
use crate::block::Motion;
use crate::midi_map::builtin::{Builtin, builtin, slide_only};
use crate::midi_map::{Binding, CcKind, Input, MAP_LEN, Span};
use crate::mpe;
use crate::nrpn::{self, NrpnAddr};
use crate::project::PartId;
use chimera_hal::Ms;
use chimera_midi::ctl::{Ctl, DataValue, Dir, Sel};
use chimera_midi::law::place_of;
use chimera_midi::take::Place;
use chimera_midi::value::{U7, U14};

impl UiState {
    /// One message on channel `ch`: MPE's first (`cc_mpe`), then RPN 0,
    /// then each Part's bindings on the channel, or the canonical param of
    /// an NRPN none of them names.
    pub(super) fn cc_control(&mut self, ch: crate::MidiChannel, c: &Ctl, now: Ms) {
        if self.cc_mpe(ch, c) {
            return;
        }
        if self.cc_dedicated(ch, c, now) {
            return;
        }
        for p in PartId::ALL {
            if self.project.part(p).mix.channel != ch {
                continue;
            }
            match *c {
                Ctl::Data { sel, value } if sel == RPN0 => self.cc_bend(p, Some(value), None),
                Ctl::Step { sel, dir } if sel == RPN0 => self.cc_bend(p, None, Some(dir)),
                _ => {}
            }
            // The map's rows on this control take seats (ADR 0323).
            #[cfg(feature = "midi-map")]
            self.seat_where(p, |i| i.heard(c));
            let (i, map) = (p.index(), self.project.part(p).sound.map);
            let layer = *self.cc.ui().ctl.layer(i);
            let handed = self.cc.part(i).handed;
            let mut bound = false;
            for j in 0..BINDS {
                let Some(e) = bind_at(&map, &layer, j)
                    .filter(|e| e.input.heard(c) && !slide_only(&self.midi, ch, e))
                else {
                    continue;
                };
                bound = true;
                if let Some(k) = j.checked_sub(MAP_LEN) {
                    self.cc.ui().ctl.touch(i, k);
                }
                // The hand beats a message in its pass (spec § 6.2).
                if handed >> j & 1 == 0 {
                    self.cc_bound(p, j, e, c, now);
                }
            }
            match (bound, *c) {
                (
                    false,
                    Ctl::Data {
                        sel: Sel::Nrpn(n),
                        value,
                    },
                ) => self.cc_canonical(p, n, value, now),
                (false, Ctl::Cc { cc, value }) => self.cc_builtin(p, ch, cc.get(), value, now),
                _ => {}
            }
        }
    }

    /// Part `p`'s map rows whose control `hears` takes, live and on no
    /// Sound row's control, seated where none is (ADR 0323): a free seat,
    /// else the resting one heard least recently, its slot fresh. No seat
    /// resting: the row isn't seated, and its message moves nothing.
    #[cfg(feature = "midi-map")]
    fn seat_where(&mut self, p: PartId, hears: impl Fn(&Input) -> bool) {
        let s = &self.project.part(p).sound;
        let (own, engine) = (s.map, s.params.engine());
        let i = p.index();
        let (ui, pool) = self.cc.split();
        let m = pool.map(p);
        // A map of `SEATS` rows or fewer is seated whole by `reseat`.
        if m.len() <= layer::SEATS {
            return;
        }
        // Seats already hearing this message are not taken for another of
        // its rows (two rows on one control would evict each other).
        let mut hearing = 0u16;
        let seated = ui.ctl.layer(i).entries();
        let mut k = 0;
        while k < seated.len() {
            if hears(&seated[k].input) {
                hearing |= 1 << k;
            }
            k += 1;
        }
        for k in 0..m.len() {
            if !m.input(k).is_some_and(|x| hears(&x)) {
                continue;
            }
            let Some(b) = m.get(k) else {
                continue;
            };
            let seated = ui
                .ctl
                .layer(i)
                .entries()
                .iter()
                .any(|x| x.target == b.target);
            if seated || !b.target.live(engine) || layer::shadowed(&own, &b) {
                continue;
            }
            let mut rests = 0u16;
            for k in 0..layer::SEATS {
                if ui.parts[i].bind_rests(MAP_LEN + k) {
                    rests |= 1 << k;
                }
            }
            let Some(at) = ui.ctl.seat(i, b, rests & !hearing) else {
                return;
            };
            hearing |= 1 << at;
            ui.parts[i].reset_slot(MAP_LEN + at);
            ui.echo.forget(p, MAP_LEN + at);
        }
    }

    /// A CC Part `p`'s map doesn't bind, by the built-in layer (ADR
    /// 0263): its cells through canonical slots, as an unbound NRPN.
    fn cc_builtin(&mut self, p: PartId, ch: crate::MidiChannel, cc: u8, v: U7, now: Ms) {
        let e = self.project.part(p).sound.params.engine();
        match builtin(&self.midi, ch, cc, v, e) {
            Builtin::Expression(v) => self
                .project
                .set_expression(p, crate::part::Expression::new(v)),
            Builtin::Move { first, value } => {
                if let Some(n) = U14::new(first) {
                    self.cc_canonical(p, n, DataValue::Coarse(value), now);
                }
            }
            Builtin::Shift { which, at, value } => self.cc_shift(p, which, at, value),
            Builtin::None => {}
        }
    }

    /// MPE (ADR 0252): an MPE Configuration Message (RPN 6 on channel 1
    /// or 16; elsewhere it is no message of MPE's) sets that zone's members; on a zone's member channel RPN 0
    /// sets the zone's member bend, and every other control is its note's
    /// (the note path's), never a Part map's. Whether it took `c`.
    fn cc_mpe(&mut self, ch: crate::MidiChannel, c: &Ctl) -> bool {
        let msb = |v: DataValue| match v {
            DataValue::Coarse(m) => m.get(),
            DataValue::Fine(f) => f.msb().get(),
        };
        let z = self.midi.mpe;
        self.midi.mpe = match *c {
            Ctl::Data { sel, value }
                if sel == RPN6 && (ch == mpe::LOWER_MASTER || ch == mpe::UPPER_MASTER) =>
            {
                z.configured(ch, msb(value))
            }
            _ if z.member(ch).is_none() => return false,
            Ctl::Data { sel, value } if sel == RPN0 => z.with_bend_on(ch, msb(value)),
            _ => z,
        };
        true
    }

    /// A SysEx body (private #846): each Part's SysEx bindings it matches, its
    /// value 14 bits as an absolute `Jump`. No channel: a box addresses a
    /// synth, not a channel.
    pub(super) fn cc_sysex(&mut self, body: &[u8], now: Ms) {
        for p in PartId::ALL {
            // The map's SysEx rows this body moves take seats (ADR 0323).
            #[cfg(feature = "midi-map")]
            self.seat_where(p, |i| match i {
                crate::midi_map::Input::SysEx(k) => {
                    k.shape().and_then(|s| s.value(body, k.key())).is_some()
                }
                _ => false,
            });
            // The Sound's own rows, then its controller map's seats.
            let (i, map) = (p.index(), self.project.part(p).sound.map);
            let layer = *self.cc.ui().ctl.layer(i);
            let handed = self.cc.part(i).handed;
            for j in 0..BINDS {
                let Some(e) = bind_at(&map, &layer, j) else {
                    continue;
                };
                let crate::midi_map::Input::SysEx(k) = e.input else {
                    continue;
                };
                let Some(v) = k.shape().and_then(|s| s.value(body, k.key())) else {
                    continue;
                };
                if handed >> j & 1 == 0 {
                    let c = Ctl::Data {
                        sel: Sel::Nrpn(U14::from_parts(U7::ZERO, U7::ZERO)),
                        value: DataValue::Fine(v),
                    };
                    self.cc_bound(p, j, e, &c, now);
                }
            }
        }
    }

    /// RPN 0 on Part `p` (spec § 5): BEND to `Coarse(m)` semitones, clamped
    /// to `MAX_BEND`, or a step of one, through the Part's edit path.
    fn cc_bend(&mut self, p: PartId, to: Option<DataValue>, step: Option<Dir>) {
        let i = p.index();
        let cost = u8::from(knob(BEND));
        if cost > self.cc.room[i] {
            return;
        }
        let moved = match (to, step) {
            (Some(DataValue::Coarse(m)), _) => self.edit_in(p, BEND, Edit::To(semis(m))),
            (Some(DataValue::Fine(f)), _) => self.edit_in(p, BEND, Edit::To(semis(f.msb()))),
            (None, Some(d)) => self.edit_addr(p, BEND, if d == Dir::Up { 1 } else { -1 }, false),
            (None, None) => false,
        };
        self.cc.room[i] -= cost;
        self.cc.ui().stepped |= moved && p == self.active_part;
    }

    /// Entry `j`, `e`, on Part `p` hears `c`.
    fn cc_bound(&mut self, p: PartId, j: usize, e: Binding, c: &Ctl, now: Ms) {
        let (a, s) = (e.target.addr(), e.span);
        if !e.target.live(self.project.part(p).sound.params.engine()) {
            return;
        }
        let (Some(spec), Some(was)) = (a.spec(), stored(&self.project, p, a)) else {
            return;
        };
        let i = p.index();
        let m = self.cc.part(i);
        // The param as the controller sees it: where this entry put it
        // while its move is still its own, else where it is.
        let ours = match spec.motion() {
            Motion::Stepped(_) => {
                let at = (was - spec.min + 0.5) as u16;
                m.pend[j] != NO_BIN || u16::from(m.bins[j]) == at
            }
            Motion::Continuous(_) => m.ramps[j].moving(),
        };
        let place = echo::param_place(spec, was, bins_of(&self.project, a, spec));
        // Its echo heard back (private #817): a relative CC's value is no turn.
        if let (Input::Cc(_, CcKind::Relative(_)), Ctl::Cc { value, .. }) = (e.input, c) {
            let v = u16::from(value.get());
            if self.cc.ui().echo.looped(p, j, v, now) {
                return;
            }
        }
        let m = self.cc.part(i);
        let rt = &mut m.rt[j];
        let seen = match rt.wrote() {
            Some(w) if ours => w,
            _ => span_of(s, place),
        };
        let act = resolve(&e, rt, c, seen);
        // Its own echo waits (spec § 9); a place it put counts as sent.
        let sent = match act {
            Some(Action::Place(to)) => echo::level(&e.input, to),
            _ => None,
        };
        self.cc.ui().echo.heard(p, j, sent, now);
        match act {
            Some(Action::Place(to)) => self.cc_place(p, j, a, s, to, now),
            Some(Action::Detents(d)) => {
                let t = &mut self.cc.part(i).turns[j];
                *t = t.saturating_add(d);
            }
            Some(Action::Wait(_)) | None => {}
        }
    }

    /// An NRPN no binding on Part `p` names (spec § 5): its address's
    /// param, if writable and read by the Part's engine, by its law, with
    /// `Jump`, through a canonical slot's ramp or bin.
    pub(super) fn cc_canonical(&mut self, p: PartId, n: U14, v: DataValue, now: Ms) {
        let Some(t) = NrpnAddr::new(n).addr().and_then(nrpn::writable) else {
            return;
        };
        let s = &self.project.part(p).sound;
        if !t.live(s.params.engine()) {
            return;
        }
        let a = t.addr();
        let Some(spec) = a.spec() else {
            return;
        };
        let law = nrpn::law(a.block, spec);
        let code = |c: U7| {
            // The probe writes the block it reads: a copy's, never the Part's.
            let mut params = s.params.clone();
            let mut b = params.block_mut(a.block)?;
            nrpn::index_of_code(&mut *b, a.param, c)
        };
        let hi = nrpn::steps(spec);
        let Some(to) = place_of(law, v, hi, code) else {
            return;
        };
        let m = self.cc.part(p.index());
        // A sweep keeps its moving slot while none waits; else it waits
        // its turn as the others do.
        let k = match m.seat(t, m.wait[0].is_none()) {
            Seat::Move(k) => k,
            Seat::Wait => return m.wait_for(t, to),
            Seat::Handed => return,
        };
        m.unwait_addr(a);
        self.cc_canon_move(p, k, to, now);
    }

    /// Canonical slot `k` on Part `p` to `to`, by its target's law's place.
    fn cc_canon_move(&mut self, p: PartId, k: usize, to: Place, now: Ms) {
        let j = BINDS + k;
        let Some(t) = self.cc.part(p.index()).canon[k] else {
            return;
        };
        let a = t.addr();
        let Some(spec) = a.spec() else {
            return;
        };
        match spec.motion() {
            // The index the law named, exactly: no bins to cross.
            Motion::Stepped(_) => {
                let hi = nrpn::steps(spec);
                let at = (u32::from(to.get()) * u32::from(hi) + 8191) / 16383;
                let at = at.min(u32::from(NO_BIN) - 1) as u16;
                let last = &mut self.cc.part(p.index()).bins[j];
                if u16::from(*last) != at {
                    *last = at as u8;
                    self.cc_bin(p, j, a, at);
                }
            }
            Motion::Continuous(_) => self.cc_place(p, j, a, Span::FULL, to, now),
        }
    }

    /// Part `p`'s canonical targets waiting, in the order they came, each
    /// to its own slot once at rest or a free one, as far as slots free.
    pub(super) fn cc_waiting(&mut self, p: PartId, now: Ms) {
        let engine = self.project.part(p).sound.params.engine();
        let mut i = 0;
        while i < WAIT {
            let m = self.cc.part(p.index());
            let Some((t, to)) = m.wait[i] else {
                return;
            };
            if !t.live(engine) {
                m.unwait(i);
                continue;
            }
            let Seat::Move(k) = m.seat(t, false) else {
                i += 1;
                continue;
            };
            m.unwait(i);
            self.cc_canon_move(p, k, to, now);
        }
    }
}
