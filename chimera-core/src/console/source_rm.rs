// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `rm /CHIMERA/TAPES/<CRC>.SRC`: a TAPE source off the card, sealed or
//! not, unless the open project holds it in its pool, or a Part, a pool
//! Sound or a Part's recall copy plays it: its file gone would strand a
//! source that plays, streams or comes back with a program change. Another project's or a library Sound's source is theirs to
//! lose: they load it absent (`SOURCE MISSING`). Bank 2's on the unit
//! (`BoardDoor::rm_source`, `bank2.x`'s `console9source_rm` glob); bank 1
//! keeps the parse (`RmArg::Source`) and the answer's line.

use core::fmt::{self, Write};

use chimera_hal::store::{DeleteSource, StoreError};

use crate::project::{PartId, Project, SlotId, SourceId};
use crate::storage::{Stem, source_changed, source_name};
use crate::ui::UiState;

/// `ERR rm: <this>` for a source the open project uses.
pub const IN_USE: &str = "the open project uses it";

/// Whether `project` holds source `stem` in its pool (an absent one too), or a
/// Part or a pool Sound plays it: PURGE's users (`source_users`), and what it
/// hasn't taken yet.
pub fn source_used(project: &Project, stem: Stem) -> bool {
    let pool = project.pool();
    let held = SourceId::ALL
        .into_iter()
        .filter_map(|id| pool.source(id))
        .any(|entry| entry.r.stem() == stem);
    let plays = |sref: Option<crate::storage::SourceRef>| sref.is_some_and(|at| at.stem() == stem);
    held || PartId::ALL
        .into_iter()
        .any(|part| plays(project.part(part).sound.source_ref()))
        || SlotId::ALL
            .into_iter()
            .any(|slot| plays(pool.get(slot).and_then(|sound| sound.source_ref())))
}

/// Source `stem` deleted from `store`'s card, unless `ui`'s project
/// uses it (`source_used`) or a recall copy does (`recalls_source`, which
/// PURGE doesn't count): `rm`'s whole answer to `out`, `OK` or `ERR rm: <why>`.
/// Deleted, or broken off in the middle, the SOURCE cell lists the card again
/// (`source_changed`).
pub fn rm_source<S: DeleteSource>(
    stem: Stem,
    ui: &UiState,
    store: &mut S,
    out: &mut dyn Write,
) -> fmt::Result {
    let gone = match source_used(ui.project(), stem) || recalled(ui, stem) {
        true => Err(IN_USE),
        false => store
            .mount()
            .and_then(|vol| {
                let gone = store.delete_source(vol, source_name(stem));
                // One that broke off may have taken the name off the card.
                if !matches!(gone, Err(StoreError::NotFound)) {
                    source_changed();
                }
                gone
            })
            // Every other refusal in the store's own words.
            .map_err(|err| match matches!(err, StoreError::NotFound) {
                true => "not found",
                false => err.message(),
            }),
    };
    match gone {
        Ok(()) => out.write_str("OK\n"),
        Err(why) => writeln!(out, "ERR rm: {why}"),
    }
}

#[cfg(feature = "midi-map")]
fn recalled(ui: &UiState, stem: Stem) -> bool {
    ui.recalls_source(stem)
}

/// No map, no program change, no recall copy.
#[cfg(not(feature = "midi-map"))]
fn recalled(_: &UiState, _: Stem) -> bool {
    false
}
