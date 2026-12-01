// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The notes played, as the audio thread shows the UI: the keys held, the
//! last note in and the pitch it sounds at. A few relaxed atomic ops per
//! note event (never per sample or block), read by the screensaver.
//! Global, as `meter`'s: a test binary that publishes owns them.

use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// Held keys, a 128-bit set a MIDI channel: word `channel * 4 + key / 32`.
static HELD: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];
static LAST_IN: AtomicU32 = AtomicU32::new(0);
static LAST_OUT: AtomicU32 = AtomicU32::new(0);
/// The last Part that refused a live key, its index + 1, until the UI takes
/// it; 0 for none.
static REFUSED: AtomicUsize = AtomicUsize::new(0);
const VALID: u32 = 1 << 31;

/// The last note received: key, velocity and the Part it played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteIn {
    pub note: u8,
    pub vel: u8,
    pub part: crate::project::PartId,
}

/// The pitch the last note sounds at: the note after snap, and the Part's
/// PITCH + FINE offset in cents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteOut {
    pub note: u8,
    pub cents: i16,
}

impl NoteOut {
    /// Cents above MIDI note 0, 100 per semitone.
    pub fn total_cents(self) -> i32 {
        self.note as i32 * 100 + self.cents as i32
    }
}

/// Audio: a key went down on `part`, sounding `note` at `cents` offset.
pub fn note_on(channel: u8, part: crate::project::PartId, key: u8, vel: u8, note: u8, cents: i16) {
    HELD[word(channel, key)].fetch_or(1 << (key & 31), Ordering::Relaxed);
    LAST_IN.store(
        VALID | (part.index() as u32 & 15) << 14 | (vel as u32 & 127) << 7 | key as u32 & 127,
        Ordering::Relaxed,
    );
    LAST_OUT.store(
        VALID | (cents as u16 as u32) << 8 | note as u32 & 127,
        Ordering::Relaxed,
    );
}

/// Audio: a key came up on `channel`.
pub fn note_off(channel: u8, key: u8) {
    HELD[word(channel, key)].fetch_and(!(1 << (key & 31)), Ordering::Relaxed);
}

fn word(channel: u8, key: u8) -> usize {
    (channel as usize & 15) * 4 + (key as usize >> 5 & 3)
}

/// A key is held on `channel` (MIXER › PRT's key marks, ADR 0293).
#[inline(always)]
pub fn channel_held(channel: u8) -> bool {
    HELD[(channel as usize & 15) * 4..][..4]
        .iter()
        .any(|w| w.load(Ordering::Relaxed) != 0)
}

/// Nothing is held on `channel`.
pub fn clear_channel(channel: u8) {
    for w in &HELD[(channel as usize & 15) * 4..][..4] {
        w.store(0, Ordering::Relaxed);
    }
}

/// Audio: a live key played nothing on `part`, whose TAPE refused it
/// (`Instrument::refuses`).
pub fn refused(part: crate::project::PartId) {
    REFUSED.store(part.index() + 1, Ordering::Relaxed);
}

/// The last Part that refused a live key since the last call.
#[inline(always)]
pub fn take_refused() -> Option<crate::project::PartId> {
    let last = REFUSED.swap(0, Ordering::Relaxed).checked_sub(1)?;
    crate::project::PartId::ALL.get(last).copied()
}

/// Nothing is held: the voices were killed, or no voice holds a key (a
/// lost note-off).
pub fn clear_held() {
    for w in &HELD {
        w.store(0, Ordering::Relaxed);
    }
}

/// Any key held on any channel.
pub fn any_held() -> bool {
    HELD.iter().any(|w| w.load(Ordering::Relaxed) != 0)
}

/// Inlined: the screensaver and PIT's tuner (bank 2's) each take their own.
#[inline(always)]
pub fn last_in() -> Option<NoteIn> {
    let w = LAST_IN.load(Ordering::Relaxed);
    if w & VALID == 0 {
        return None;
    }
    // `note_on` stored a `PartId`'s index: always one.
    Some(NoteIn {
        note: (w & 127) as u8,
        vel: (w >> 7 & 127) as u8,
        part: crate::project::PartId::new((w >> 14 & 15) as u8)?,
    })
}

#[inline(always)]
pub fn last_out() -> Option<NoteOut> {
    let w = LAST_OUT.load(Ordering::Relaxed);
    (w & VALID != 0).then_some(NoteOut {
        note: (w & 127) as u8,
        cents: (w >> 8) as u16 as i16,
    })
}

/// The held keys across every channel, each key number once, lowest
/// first: the first `N` of them, and how many there are in all.
pub fn held<const N: usize>() -> ([u8; N], usize) {
    let mut out = [0u8; N];
    let mut total = 0;
    for key in 0..128u8 {
        let down =
            (0..16).any(|ch| HELD[word(ch, key)].load(Ordering::Relaxed) >> (key & 31) & 1 != 0);
        if down {
            if total < N {
                out[total] = key;
            }
            total += 1;
        }
    }
    (out, total)
}
