// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{COLS, KNOB_COUNT, KNOBS, KnobDelta, KnobMove, MOVES, ROUTES};
use crate::modulation::MAX_MOD_SOURCES;
use crate::preset::Sound;
use crate::project::Loads;
use crate::tracked::{Stamp, Tracked};

/// Some of `KNOBS`, a bit each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KnobSet(u128);

const _: () = assert!(KNOB_COUNT < 128);

impl KnobSet {
    pub const EMPTY: Self = Self(0);

    pub(super) fn put(&mut self, i: usize, on: bool) {
        let b = 1u128 << i;
        self.0 = if on { self.0 | b } else { self.0 & !b };
    }

    pub(super) fn has(self, i: usize) -> bool {
        self.0 & (1 << i) != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub(super) fn iter(self) -> impl Iterator<Item = usize> {
        let mut bits = self.0;
        core::iter::from_fn(move || {
            (bits != 0).then(|| {
                let i = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                i
            })
        })
    }
}

impl KnobDelta {
    /// Moves pushed so far, wrapping; an overflow adds `MOVES + 1`: for
    /// the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn count(&self) -> u32 {
        self.count
    }

    /// The newest move's `(from, to)`: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn last_move(&self) -> Option<(f32, f32)> {
        let n = self.count.checked_sub(1)?;
        let m = self.moves[n as usize % MOVES];
        Some((m.from, m.to))
    }

    /// The moves since `seen` was the count, oldest first; `None` past the
    /// window.
    pub(super) fn since(&self, seen: u32) -> Option<impl Iterator<Item = KnobMove> + '_> {
        let n = self.count.wrapping_sub(seen);
        (n as usize <= MOVES).then(|| (seen..self.count).map(|c| self.moves[c as usize % MOVES]))
    }

    pub(super) fn push(&mut self, m: KnobMove) {
        self.moves[self.count as usize % MOVES] = m;
        self.count = self.count.wrapping_add(1);
    }

    /// Past the window, so the audio lands every knob.
    fn overflow(&mut self) {
        self.count = self.count.wrapping_add(MOVES as u32 + 1);
    }
}

/// The UI side of the knobs (ADR 0115, 0116): each Part's knob values and
/// FREQ and Q route amounts as last published, and its delta. A Part
/// whose Sound's stamp hasn't moved is not diffed: a publish costs a
/// compare a Part, and an edit one diff of the edited Part, reading and
/// placing its knobs on the UI's time. All zeros: `.bss`, no flash copy.
pub struct KnobPublisher {
    parts: [Published; crate::hw::MAX_PARTS],
}

#[derive(Clone, Copy)]
struct Published {
    of: Stamp,
    loads: Loads,
    v: [u32; KNOB_COUNT],
    /// The knobs its Sound moves itself (SCRUB's POSITION): a move to them
    /// lands, and a change of it is a move.
    own: KnobSet,
    routes: [[i8; MAX_MOD_SOURCES]; 2],
    delta: KnobDelta,
}

impl Default for KnobPublisher {
    fn default() -> Self {
        Self::new()
    }
}

impl KnobPublisher {
    pub const fn new() -> Self {
        Self {
            parts: [Published {
                of: Stamp::NONE,
                loads: Loads::NONE,
                v: [0; KNOB_COUNT],
                own: KnobSet::EMPTY,
                routes: [[0; MAX_MOD_SOURCES]; 2],
                delta: KnobDelta {
                    count: 0,
                    moves: [KnobMove {
                        knob: 0,
                        from: 0.0,
                        to: 0.0,
                    }; MOVES],
                    of: Stamp::NONE,
                },
            }; crate::hw::MAX_PARTS],
        }
    }

    /// Part `i`'s delta for `sound`, `loads` its Sound loads: a move for
    /// each knob whose value differs from the last publish's. A new Sound
    /// sends none: the audio lands it (its `loads` moved).
    pub fn publish(&mut self, i: usize, sound: &Tracked<Sound>, loads: Loads) -> KnobDelta {
        let s = &mut self.parts[i];
        if s.of == sound.stamp() && s.loads == loads {
            return s.delta;
        }
        let new = s.of == Stamp::NONE || s.loads != loads;
        let p = &sound.params;
        let (mut moves, mut n) = ([KnobMove::default(); MOVES + 1], 0);
        let mut own = KnobSet::EMPTY;
        for (j, k) in KNOBS.iter().enumerate() {
            let v = k.value(p);
            own.put(j, p.moves_itself(k.addr));
            let flips = own.has(j) != s.own.has(j);
            if !new && (v.to_bits() != s.v[j] || flips) {
                let to = k.place(v);
                let from = if own.has(j) {
                    to
                } else {
                    k.place(f32::from_bits(s.v[j]))
                };
                moves[n.min(MOVES)] = KnobMove {
                    knob: j as u8,
                    from,
                    to,
                };
                n += 1;
            }
            s.v[j] = v.to_bits();
        }
        let m = &sound.mod_state;
        let mut routes = false;
        for (was, col) in s.routes.iter_mut().zip(COLS) {
            // Rolled: ten rows unrolled cost bank 1 (ADR 0236).
            for (src, was) in was
                .iter_mut()
                .enumerate()
                .take(core::hint::black_box(MAX_MOD_SOURCES))
            {
                let a = m.fixed_amount(src, col);
                routes |= a != *was;
                *was = a;
            }
        }
        if routes && !new {
            moves[n.min(MOVES)] = KnobMove {
                knob: ROUTES,
                from: 0.0,
                to: 0.0,
            };
            n += 1;
        }
        (s.of, s.loads, s.own) = (sound.stamp(), loads, own);
        if n > MOVES {
            s.delta.overflow();
        } else {
            for m in &moves[..n] {
                s.delta.push(*m);
            }
        }
        s.delta.of = sound.stamp();
        s.delta
    }
}
