// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The console's word to the SOURCE cell that the card's sources moved, as
//! `midi_map::map_put` is for maps.

/// Changes the console has made in `TAPES`, wrapping. The unit's one card:
/// a static.
#[cfg(target_os = "none")]
static CHANGES: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

// A host's: each thread its own (a test is a thread, a card of its own), as
// the desktop runs its console and UI on one.
#[cfg(not(target_os = "none"))]
extern crate std;
#[cfg(not(target_os = "none"))]
std::thread_local!(static CHANGES: core::cell::Cell<u8> = const { core::cell::Cell::new(0) });

/// How many times the console has changed `TAPES`: a listing made at
/// another count is stale.
pub fn source_changes() -> u8 {
    #[cfg(target_os = "none")]
    return CHANGES.load(core::sync::atomic::Ordering::Relaxed);
    #[cfg(not(target_os = "none"))]
    CHANGES.with(core::cell::Cell::get)
}

/// The console changed `TAPES`: a source deleted, or one coming in.
pub fn source_changed() {
    #[cfg(target_os = "none")]
    CHANGES.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    #[cfg(not(target_os = "none"))]
    CHANGES.with(|count| count.set(count.get().wrapping_add(1)));
}
