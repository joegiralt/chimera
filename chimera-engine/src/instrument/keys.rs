// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::MidiNote;

/// A set of MIDI keys, a bit each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NoteSet(u128);

impl NoteSet {
    pub(crate) const EMPTY: NoteSet = NoteSet(0);

    pub(crate) const fn with(self, n: MidiNote) -> NoteSet {
        NoteSet(self.0 | 1 << n.get())
    }

    pub(crate) const fn without(self, n: MidiNote) -> NoteSet {
        NoteSet(self.0 & !(1 << n.get()))
    }

    pub(crate) const fn contains(self, n: MidiNote) -> bool {
        self.0 & 1 << n.get() != 0
    }

    pub(crate) const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The lowest key in the set.
    pub(crate) fn lowest(self) -> Option<MidiNote> {
        (!self.is_empty()).then(|| MidiNote::new(self.0.trailing_zeros() as u8))?
    }
}

/// The keys down on a voice, and the latest few in strike order: a shared
/// voice re-snaps from the latest key still down, last-note priority
/// (private issue #321). Past `RECENT` keys on
/// one voice, the oldest drop from the order and the lowest stands in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HeldKeys {
    set: NoteSet,
    /// Newest first; only keys in `set`.
    recent: [Option<MidiNote>; HeldKeys::RECENT],
}

impl HeldKeys {
    const RECENT: usize = 4;

    pub(crate) const EMPTY: HeldKeys = HeldKeys {
        set: NoteSet::EMPTY,
        recent: [None; HeldKeys::RECENT],
    };

    /// `n` struck: now the latest.
    pub(crate) fn with(self, n: MidiNote) -> HeldKeys {
        let mut recent = [None; HeldKeys::RECENT];
        recent[0] = Some(n);
        let older = self.recent.into_iter().flatten().filter(|&k| k != n);
        for (slot, k) in recent[1..].iter_mut().zip(older) {
            *slot = Some(k);
        }
        HeldKeys {
            set: self.set.with(n),
            recent,
        }
    }

    pub(crate) fn without(self, n: MidiNote) -> HeldKeys {
        let mut recent = [None; HeldKeys::RECENT];
        let rest = self.recent.into_iter().flatten().filter(|&k| k != n);
        for (slot, k) in recent.iter_mut().zip(rest) {
            *slot = Some(k);
        }
        HeldKeys {
            set: self.set.without(n),
            recent,
        }
    }

    pub(crate) const fn contains(self, n: MidiNote) -> bool {
        self.set.contains(n)
    }

    pub(crate) const fn is_empty(self) -> bool {
        self.set.is_empty()
    }

    /// The latest key struck that is still down.
    pub(crate) fn latest(self) -> Option<MidiNote> {
        self.recent[0].or_else(|| self.set.lowest())
    }
}
