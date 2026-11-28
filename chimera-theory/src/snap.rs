// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Chord, Key, Note, PitchClass};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SnapTo {
    Scale(Key),
    Chord(Chord),
}

impl SnapTo {
    const fn mask(self) -> u16 {
        match self {
            SnapTo::Scale(s) => s.mask(),
            SnapTo::Chord(c) => c.tones.0,
        }
    }

    pub const fn contains(self, pc: PitchClass) -> bool {
        self.mask() & pc.bit() != 0
    }
}

/// The nearest note in `to`, staying inside 0..=127; a tie goes down.
/// A chord snaps to exactly its tones.
pub const fn snap(note: Note, to: SnapTo) -> Note {
    snap_in(note, to.mask())
}

/// The most semitones `snap` moves `note` up, to any set: it looks down
/// first, so the nearest class above is at most 5 away, unless the one
/// below would fall under note 0.
pub const fn snap_reach_up(note: Note) -> u8 {
    if note.0 < 6 { 11 } else { 5 }
}

/// `snap` to the pitch classes in `set` (non-empty).
pub(super) const fn snap_in(note: Note, set: u16) -> Note {
    let n = note.0 as i16;
    let mut d = 0;
    // Every set holds a pitch class, so one side hits within 11.
    while d < 12 {
        let (a, b) = (n - d, n + d);
        if a >= 0 && set & (1 << (a % 12)) != 0 {
            return Note(a as u8);
        }
        if b <= 127 && set & (1 << (b % 12)) != 0 {
            return Note(b as u8);
        }
        d += 1;
    }
    note
}
