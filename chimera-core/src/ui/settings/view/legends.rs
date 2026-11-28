// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::manage::Note;
use super::super::tree::Kind;

/// Which keys the footer's legend names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegendFor {
    Opens,
    Action,
    /// An action that doesn't apply now.
    Dimmed,
    Later,
    Leaf,
    /// A leaf with nothing to edit.
    ReadOnly,
    Prompt,
    Naming,
    ManageList,
    ManageCommands,
    /// A MANAGE command that doesn't apply, and why.
    ManageDimmed(Option<Note>),
    ManageLater,
    /// LOAD PROJECT's rows.
    Load,
    /// MIDI MAP's keys.
    #[cfg(feature = "midi-map")]
    Map,
    /// MIDI MAP's row 0: the controller map (ADR 0226).
    #[cfg(feature = "midi-map")]
    MapPick,
}

impl LegendFor {
    /// The legend for a list's bar on a row of `kind`.
    pub fn of(kind: Kind) -> Self {
        match kind {
            Kind::List(_) | Kind::Leaf(_) | Kind::Screen(_) => LegendFor::Opens,
            Kind::Act(_) => LegendFor::Action,
            Kind::Later(_) => LegendFor::Later,
        }
    }
}

/// The footer's key legend; `at_top`: MENU closes SETTINGS.
pub fn legend(on: LegendFor, at_top: bool) -> &'static str {
    use LegendFor as L;
    match (on, at_top) {
        (L::Opens, false) => "EDIT OPEN · MENU BACK",
        (L::Opens, true) => "EDIT OPEN · MENU CLOSE",
        (L::Action, false) => "EDIT RUN · MENU BACK",
        (L::Action, true) => "EDIT RUN · MENU CLOSE",
        (L::Dimmed, false) => "MENU BACK",
        (L::Dimmed, true) => "MENU CLOSE",
        (L::Later, false) => "LATER · MENU BACK",
        (L::Later, true) => "LATER · MENU CLOSE",
        (L::Leaf, _) => "A-F EDIT · MENU BACK",
        (L::ReadOnly, _) => "MENU BACK",
        (L::Prompt, _) => "EDIT OK · MENU BACK",
        (L::Naming, _) => "EDIT SAVE · MENU BACK",
        (L::ManageList, _) => "EDIT COMMANDS · MENU BACK",
        (L::ManageCommands, _) => "EDIT RUN · MENU LIST",
        (L::ManageDimmed(None), _) => "MENU LIST",
        (L::ManageDimmed(Some(Note::LoadToRename)), _) => "LOAD TO RENAME · MENU LIST",
        (L::ManageLater, _) => "LATER · MENU LIST",
        (L::Load, _) => "EDIT LOAD · MENU BACK",
        #[cfg(feature = "midi-map")]
        (L::Map, _) => "A MOVE · MIX+MINUS DELETES",
        #[cfg(feature = "midi-map")]
        (L::MapPick, _) => "B PICK · EDIT SAVE",
    }
}
