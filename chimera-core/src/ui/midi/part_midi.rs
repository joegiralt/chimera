// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::ramp::Ramp;
use super::resolve::BindRuntime;
use super::{BINDS, CANON, NO_BIN, PartMidi, SLOTS, WAIT};
use crate::addr::ParamAddr;
use crate::midi_map::Mappable;
use crate::project::Loads;
use chimera_midi::take::Place;

/// `v` in each of the `n` slots from `p`: a rest image built in place by
/// a few stores, not copied from a mostly-zero static (ADR 0251).
///
/// # Safety
/// `p` is valid for `n` writes of `T`.
#[inline(always)]
pub(crate) unsafe fn fill<T: Copy>(p: *mut T, n: usize, v: T) {
    for i in 0..n {
        // SAFETY: `i < n`, and the caller's `p` holds `n`.
        unsafe { p.add(i).write(v) };
    }
}

/// A Part's slots at rest, built at `p`: one copy, bank 2's.
///
/// # Safety
/// `p` is valid for a write of `PartMidi`.
#[inline(never)]
pub(super) unsafe fn rest_at(p: *mut PartMidi) {
    use core::ptr::addr_of_mut;
    // SAFETY: each field of the caller's `*p`, written whole.
    unsafe {
        fill(
            addr_of_mut!((*p).ramps).cast::<Ramp>(),
            SLOTS,
            Ramp::rest(0.0),
        );
        addr_of_mut!((*p).bins).write_bytes(NO_BIN, 1);
        addr_of_mut!((*p).pend).write_bytes(NO_BIN, 1);
        fill(
            addr_of_mut!((*p).rt).cast::<BindRuntime>(),
            BINDS,
            BindRuntime::NEW,
        );
        addr_of_mut!((*p).turns).write_bytes(0, 1);
        fill(
            addr_of_mut!((*p).canon).cast::<Option<Mappable>>(),
            CANON,
            None,
        );
        fill(
            addr_of_mut!((*p).wait).cast::<Option<(Mappable, Place)>>(),
            WAIT,
            None,
        );
        addr_of_mut!((*p).cursor).write(0);
        addr_of_mut!((*p).loads).write(Loads::NONE);
        addr_of_mut!((*p).handed).write(0);
        #[cfg(feature = "midi-map")]
        addr_of_mut!((*p).keep).write(false);
    }
}

impl PartMidi {
    /// At rest: its map changed (a learn, a load), and its slots are
    /// indexed by entry. The loads it was heard on, the hand's turns this
    /// pass and KEEP MAP stand.
    pub(super) fn reset(&mut self) {
        let (loads, handed) = (self.loads, self.handed);
        #[cfg(feature = "midi-map")]
        let keep = self.keep;
        // SAFETY: `self` is a `PartMidi`'s place; every field is `Copy`.
        unsafe { rest_at(self) };
        (self.loads, self.handed) = (loads, handed);
        #[cfg(feature = "midi-map")]
        {
            self.keep = keep;
        }
    }

    /// Binding slot `j` rests: no ramp moving, no bin or detents
    /// waiting, not the hand's this pass. A seat that rests may be taken.
    // Inlined into its one caller: a call the outliner shares lands in
    // bank 1 (ADR 0175).
    #[inline(always)]
    pub(super) fn bind_rests(&self, j: usize) -> bool {
        !self.ramps[j].moving()
            && self.pend[j] == NO_BIN
            && self.turns.get(j).is_none_or(|&t| t == 0)
            && self.handed >> j & 1 == 0
    }

    /// Binding slot `j` at rest, its takeover fresh: a seat taken by
    /// another row (an evicted PICKUP row waits to pick up again).
    // Inlined into its one caller: a call the outliner shares lands in
    // bank 1 (ADR 0175).
    #[inline(always)]
    pub(super) fn reset_slot(&mut self, j: usize) {
        if j >= BINDS {
            return;
        }
        (self.ramps[j], self.bins[j], self.pend[j]) = (Ramp::rest(0.0), NO_BIN, NO_BIN);
        (self.rt[j], self.turns[j]) = (BindRuntime::NEW, 0);
    }

    /// Canonical slot `k` is free to move: at rest, no bin waiting, and
    /// not the hand's this pass (its target's message would be refused).
    pub(super) fn rests(&self, k: usize) -> bool {
        let j = BINDS + k;
        !self.ramps[j].moving() && self.pend[j] == NO_BIN && self.handed >> j & 1 == 0
    }

    /// Where canonical target `t` goes now: its own slot at rest (or still
    /// moving, if `sweep`), else a free one, taken for it. One copy, bank
    /// 2's: inlined twice, its compare is left in bank 1 (ADR 0175).
    #[inline(never)]
    pub(super) fn seat(&mut self, t: Mappable, sweep: bool) -> Seat {
        if let Some(k) = self.canon.iter().position(|&c| c == Some(t)) {
            return if self.handed >> (BINDS + k) & 1 != 0 {
                Seat::Handed
            } else if sweep || self.rests(k) {
                Seat::Move(k)
            } else {
                Seat::Wait
            };
        }
        let Some(k) = (0..CANON).find(|&k| self.rests(k)) else {
            return Seat::Wait;
        };
        let j = BINDS + k;
        self.canon[k] = Some(t);
        (self.ramps[j], self.bins[j]) = (Ramp::rest(0.0), NO_BIN);
        Seat::Move(k)
    }

    /// `t` waits to move to `to`: its place, if it waits already, else last
    /// in line. A full line's oldest gives way: the newest is the hand's.
    pub(super) fn wait_for(&mut self, t: Mappable, to: Place) {
        let at = self.wait.iter().position(|w| w.is_none_or(|(u, _)| u == t));
        let i = at.unwrap_or_else(|| {
            self.unwait(0);
            WAIT - 1
        });
        self.wait[i] = Some((t, to));
    }

    /// The wait at `i` leaves the line; the rest close up.
    pub(super) fn unwait(&mut self, i: usize) {
        for x in i..WAIT - 1 {
            self.wait[x] = self.wait[x + 1];
        }
        self.wait[WAIT - 1] = None;
    }

    /// `a` no longer waits.
    pub(super) fn unwait_addr(&mut self, a: ParamAddr) {
        let at = self
            .wait
            .iter()
            .position(|w| w.is_some_and(|(u, _)| u.addr() == a));
        if let Some(i) = at {
            self.unwait(i);
        }
    }
}

/// Where a canonical target goes now (`PartMidi::seat`).
pub(super) enum Seat {
    Move(usize),
    Wait,
    /// The hand turned it this pass: the message is refused (spec § 6.2).
    Handed,
}
