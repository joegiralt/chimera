// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The notes a bench row plays (private #1154): twelve distinct ones.

use chimera_engine::MidiNote;
use chimera_engine::hw::MAX_VOICES;

/// The note voice `voice_idx` plays in a row from `low` up by `step`:
/// `low + step * voice_idx` while that is a MIDI note, so 1..8 voices play
/// the notes they always have; past 127 the notes fold back half a step
/// over the first ones (`low + step / 2 + step * k`), so twelve voices
/// play twelve distinct notes (at step 12 the 9th to 12th all fell back
/// to A4, one voice).
pub fn note(low: u8, step: u8, voice_idx: usize) -> MidiNote {
    MidiNote::new(number(low, step, voice_idx)).unwrap_or(MidiNote::A4)
}

const fn number(low: u8, step: u8, voice_idx: usize) -> u8 {
    assert!(step > 0, "a step of 0 gives one note");
    let (low, step, idx) = (low as usize, step as usize, voice_idx);
    let fits = (127 - low) / step + 1;
    let note = if idx < fits {
        low + step * idx
    } else {
        low + step / 2 + step * (idx - fits)
    };
    if note > 127 { 69 } else { note as u8 }
}

/// Whether `low` up by `step` gives `MAX_VOICES` distinct notes.
const fn distinct(low: u8, step: u8) -> bool {
    let mut idx = 0;
    while idx < MAX_VOICES {
        let mut other = 0;
        while other < idx {
            if number(low, step, idx) == number(low, step, other) {
                return false;
            }
            other += 1;
        }
        idx += 1;
    }
    true
}
// Every row's (low, step): ALGO, VA, WARM and ROUTING; MODAL; FORMANT; VA NOTE.
const _: () = assert!(distinct(36, 12) && distinct(48, 5) && distinct(36, 10));
const _: () = assert!(distinct(24, 1) && distinct(116, 1));
