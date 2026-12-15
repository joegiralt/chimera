// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The lost-cluster sweep's trigger (ADR 0094): a boot sweeps only when
//! the card's mark owes it (an unclean change, fewer than `DOUBT_HALT`
//! doubting boots in a row, or a sweep asked for), and a sweep that
//! settles clears the mark. A card too big for a boot's sweep is swept
//! only when asked (ADR 0409). Nothing sweeps in the running synth: the
//! bitmap needs the arena's gap as it is before a project loads.

use chimera_hal::store::{
    Doubt, Mark, Store, StoreError, Strike, Sweep, SweepRun, SweepStats, Then, Trigger, VolumeId,
};

/// The boot's sweep: the mark read, then the sweep if it owes one or
/// didn't read; `began` is called before it, so the screen can say why the
/// boot takes seconds. A clean boot costs the mount and the mark's few
/// blocks.
#[optimize(size)]
pub fn boot_sweep(
    s: &mut impl Store,
    mode: Sweep,
    marks: &mut [u8],
    began: impl FnOnce(),
) -> SweepRun {
    let vol = match s.mount() {
        Ok(v) => v,
        Err(e) => return no_card(mode, Trigger::Unread, e),
    };
    let why = match s.mark(vol) {
        Ok(m) if !m.owes_sweep() => return SweepRun::Skipped(m),
        Ok(Mark::Asked(_)) => Trigger::Asked,
        Ok(m) => Trigger::Owed(m),
        Err(_) => Trigger::Unread,
    };
    began();
    run(s, vol, mode, why, marks)
}

#[optimize(size)]
fn run(s: &mut impl Store, vol: VolumeId, mode: Sweep, why: Trigger, marks: &mut [u8]) -> SweepRun {
    let seen = s.sweep(vol, mode, why, marks);
    let then = match &seen {
        Ok(swept) => match s.settle(vol, swept) {
            Ok(true) => Then::Cleared,
            Ok(false) => Then::Kept,
            Err(_) => Then::Failed,
        },
        Err((doubt, _)) => match strike(*doubt, why).map(|strike| s.note_doubt(vol, strike)) {
            Some(Ok(Mark::Doubted(n))) => Then::Doubted(n),
            Some(Ok(Mark::Unfinished)) => Then::GaveUp,
            Some(Ok(_)) | None => Then::Kept,
            Some(Err(_)) => Then::Failed,
        },
    };
    SweepRun::Ran {
        mode,
        why,
        seen,
        then,
    }
}

/// What a doubt does to the mark, if anything. No card, a swap or an
/// unmountable one has none to note it on. A card too big to walk is given
/// up at once, asked or not, unless its mark didn't read: it may be clean,
/// and the next boot reads it again. Any other doubt counts a boot toward
/// the halt, an asked sweep's none.
#[optimize(size)]
fn strike(doubt: Doubt, why: Trigger) -> Option<Strike> {
    match (doubt, why) {
        (
            Doubt::Card(
                StoreError::NoCard | StoreError::VolumeChanged(_) | StoreError::Unsupported(_),
            ),
            _,
        ) => None,
        (_, Trigger::Unread) if doubt.is_size() => None,
        (_, Trigger::Owed(_) | Trigger::Asked) if doubt.is_size() => Some(Strike::GiveUp),
        (_, Trigger::Asked) => Some(Strike::PutBack),
        (_, Trigger::Owed(_) | Trigger::Unread) => Some(Strike::Count),
    }
}

#[optimize(size)]
fn no_card(mode: Sweep, why: Trigger, e: StoreError) -> SweepRun {
    SweepRun::Ran {
        mode,
        why,
        seen: Err((Doubt::Card(e), SweepStats::default())),
        then: Then::Kept,
    }
}
