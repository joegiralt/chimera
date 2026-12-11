// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The SETTINGS tree: rows with a kind, one static table. A `Later` row is in the
//! table, so a feature is built out by replacing its `Later(issue(n))`
//! kind and navigation stays as it is.

#[cfg(feature = "orbit")]
use super::leaves::LIVE_SNAP_LEAF;
#[cfg(feature = "push-encoders")]
use super::leaves::PUSH_LEAF;
use super::leaves::{
    ABOUT_LEAF, AUDIO_LOAD_LEAF, CHANNELS_LEAF, FOLLOW_LEAF, MAP_LEAF, OUTPUTS_LEAF, OnePage,
    POOL_LEAF, RANDOM_LEAF, SAVER_LEAF, TEXT_LEAF, THEME_LEAF, TUNING_LEAF,
};
use core::num::NonZeroU16;

#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub label: &'static str,
    /// The breadcrumb's name for this row, at most 8 characters.
    pub crumb: &'static str,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug)]
pub enum Kind {
    List(&'static [Row]),
    /// One page: `OnePage` holds no more.
    Leaf(&'static OnePage),
    /// A screen whose rows are built at run time.
    Screen(Screen),
    Act(Act),
    /// Not built: dimmed, and EDIT ignores it.
    Later(Issue),
}

/// A GitHub issue number: never 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Issue(NonZeroU16);

impl Issue {
    pub fn get(self) -> u16 {
        self.0.get()
    }
}

pub const fn issue(n: u16) -> Issue {
    match NonZeroU16::new(n) {
        Some(n) => Issue(n),
        None => panic!("issue number 0"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    LoadProject,
    ManageProjects,
    /// OVER SLOT nn, TO NEW SLOT nn: slot numbers are run-time.
    SaveToProj,
    /// ORBIT's SAVE TO PROJ: a row per scene slot, `OVER SCENE n` or
    /// `SCENE n` as the slot is saved or neutral.
    #[cfg(feature = "orbit")]
    SceneSaveTo,
    /// The active Part's MIDI map: a row per entry.
    #[cfg(feature = "midi-map")]
    MidiMap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    SaveProjectAs,
    PartRename,
    PartClear,
    PartReload,
    /// NAMING, then the active Part's Sound to the library.
    SaveToLibrary,
    /// ORBIT's CLEAR and RELOAD FROM PROJ, on the playing scene.
    SceneClear,
    SceneReload,
    /// OS UPGRADE: asks, then the shell restarts into the ROM loader.
    EnterDfu,
    /// PROJECT's PURGE UNUSED SOURCES: asks with the count and the bytes.
    PurgeUnusedSources,
}

const fn row(label: &'static str, kind: Kind) -> Row {
    Row {
        label,
        crumb: label,
        kind,
    }
}

const fn crumb(label: &'static str, crumb: &'static str, kind: Kind) -> Row {
    Row { label, crumb, kind }
}

use Kind::{Later, Leaf, List};

static PROJECT: [Row; 5] = [
    crumb("LOAD PROJECT", "LOAD", Kind::Screen(Screen::LoadProject)),
    crumb("SAVE PROJECT AS", "SAVE AS", Kind::Act(Act::SaveProjectAs)),
    crumb(
        "MANAGE PROJECTS",
        "MANAGE",
        Kind::Screen(Screen::ManageProjects),
    ),
    row("POOL", Leaf(&POOL_LEAF)),
    crumb(
        "PURGE UNUSED SRC",
        "PURGE",
        Kind::Act(Act::PurgeUnusedSources),
    ),
];

/// The active Part's list: its crumb is `PART n`. LIVE SNAP snaps to
/// ORBIT's chord: none without it (private #323).
pub static PART: [Row; 6 + cfg!(feature = "orbit") as usize + cfg!(feature = "midi-map") as usize] = [
    row("RENAME", Kind::Act(Act::PartRename)),
    row("CLEAR", Kind::Act(Act::PartClear)),
    crumb("SAVE TO PROJ", "SAVE TO", Kind::Screen(Screen::SaveToProj)),
    crumb("RELOAD FROM PROJ", "RELOAD", Kind::Act(Act::PartReload)),
    #[cfg(feature = "orbit")]
    crumb("LIVE SNAP", "SNAP", Leaf(&LIVE_SNAP_LEAF)),
    crumb(
        "SAVE TO LIBRARY",
        "SAVE TO LIB",
        Kind::Act(Act::SaveToLibrary),
    ),
    crumb("RANDOMIZE", "RANDOM", Leaf(&RANDOM_LEAF)),
    #[cfg(feature = "midi-map")]
    row("MIDI MAP", Kind::Screen(Screen::MidiMap)),
];

/// PART's SAVE TO LIBRARY row, found at compile time.
pub const SAVE_TO_LIB_ROW: u8 = {
    let mut j = 0;
    loop {
        assert!(j < PART.len(), "no SAVE TO LIBRARY under PART");
        if matches!(PART[j].kind, Kind::Act(Act::SaveToLibrary)) {
            break j as u8;
        }
        j += 1;
    }
};

/// PART's MIDI MAP row, found at compile time.
#[cfg(feature = "midi-map")]
pub const MIDI_MAP_ROW: u8 = {
    let mut j = 0;
    loop {
        assert!(j < PART.len(), "no MIDI MAP under PART");
        if matches!(PART[j].kind, Kind::Screen(Screen::MidiMap)) {
            break j as u8;
        }
        j += 1;
    }
};

/// The playing scene's list: its crumb is `SCENE n`.
#[cfg(feature = "orbit")]
pub static ORBIT: [Row; 4] = [
    // private issue #298
    row("RENAME", Later(issue(298))),
    row("CLEAR", Kind::Act(Act::SceneClear)),
    crumb("SAVE TO PROJ", "SAVE TO", Kind::Screen(Screen::SceneSaveTo)),
    crumb("RELOAD FROM PROJ", "RELOAD", Kind::Act(Act::SceneReload)),
];

/// ORBIT's row, chosen by the feature: the tree is a static table, so no
/// run-time flag could pick it.
#[cfg(feature = "orbit")]
const ORBIT_KIND: Kind = List(&ORBIT);
// private issue #262
#[cfg(not(feature = "orbit"))]
const ORBIT_KIND: Kind = Later(issue(262));

/// SYNC drives ORBIT's transport: without ORBIT there is nothing to drive.
#[cfg(feature = "orbit")]
const SYNC_KIND: Kind = Leaf(&super::leaves::SYNC_LEAF);
// private issue #264
#[cfg(not(feature = "orbit"))]
const SYNC_KIND: Kind = Later(issue(264));

static MIDI: [Row; 6] = [
    row("SYNC", SYNC_KIND),
    crumb("PORT CONFIG", "PORT", Later(issue(265))),
    row("CHANNELS", Leaf(&CHANNELS_LEAF)),
    crumb(
        "CONTROL CHANNELS",
        "CONTROL",
        Leaf(&super::leaves::CONTROL_LEAF),
    ),
    row("ECHO", Leaf(&super::leaves::ECHO_LEAF)),
    row("MPE", Leaf(&super::leaves::MPE_LEAF)),
];

static AUDIO: [Row; 3 + cfg!(feature = "usb-audio") as usize] = [
    row("OUTPUTS", Leaf(&OUTPUTS_LEAF)),
    row("SENDS", Later(issue(259))),
    row("TUNING", Leaf(&TUNING_LEAF)),
    #[cfg(feature = "usb-audio")]
    crumb("USB AUDIO", "USB", Leaf(&super::leaves::USB_AUDIO_LEAF)),
];

static PERSONALIZE: [Row; 7] = [
    row("THEME", Leaf(&THEME_LEAF)),
    crumb("SCREENSAVER", "SAVER", Leaf(&SAVER_LEAF)),
    crumb("CHAIN MAP", "MAP", Leaf(&MAP_LEAF)),
    crumb("TEXT SIZE", "TEXT", Leaf(&TEXT_LEAF)),
    crumb("PAD FOLLOW", "FOLLOW", Leaf(&FOLLOW_LEAF)),
    crumb("ALGO PAGES", "ALGO", Leaf(&super::leaves::ALGO_PAGES_LEAF)),
    row("CAMERA", Leaf(&super::leaves::CAMERA_LEAF)),
];

/// A row per DEMO page, by its short name: debug builds and tests, in
/// any profile (private #354).
#[cfg(any(debug_assertions, feature = "test-support"))]
static DEMO: [Row; super::leaves::DEMO_LEAVES.len()] = {
    use super::leaves::DEMO_LEAVES;
    let mut r = [row("", Leaf(&DEMO_LEAVES[0])); DEMO_LEAVES.len()];
    let mut i = 0;
    while i < r.len() {
        r[i] = row(DEMO_LEAVES[i].def().short, Leaf(&DEMO_LEAVES[i]));
        i += 1;
    }
    r
};

static DIAGNOSTICS: &[Row] = &[
    crumb("AUDIO LOAD", "AUD LOAD", Leaf(&AUDIO_LOAD_LEAF)),
    crumb("TEST TONE", "TONE", Later(issue(295))),
    crumb("INPUT TEST", "INPUT", Later(issue(296))),
    #[cfg(any(debug_assertions, feature = "test-support"))]
    row("DEMO", List(&DEMO)),
];

static SYSTEM: &[Row] = &[
    crumb("OS UPGRADE", "OS", Kind::Act(Act::EnterDfu)),
    row("STORAGE", Later(issue(267))),
    crumb("FORMAT CARD", "FORMAT", Later(issue(268))),
    crumb("USB CONFIG", "USB", Later(issue(269))),
    crumb("DIAGNOSTICS", "DIAG", List(DIAGNOSTICS)),
    #[cfg(feature = "push-encoders")]
    crumb("PUSH ENCODERS", "PUSH", Leaf(&PUSH_LEAF)),
    row("ABOUT", Leaf(&ABOUT_LEAF)),
];

static TOP: [Row; 8] = [
    row("PROJECT", List(&PROJECT)),
    row("PART", List(&PART)),
    row("ORBIT", ORBIT_KIND),
    crumb("MIDI CONFIG", "MIDI", List(&MIDI)),
    crumb("SYSEX DUMP", "SYSEX", Later(issue(263))),
    crumb("AUDIO ROUTING", "AUDIO", List(&AUDIO)),
    crumb("PERSONALIZE", "PERSONAL", List(&PERSONALIZE)),
    row("SYSTEM", List(SYSTEM)),
];

pub static ROOT: Row = row("SETTINGS", List(&TOP));

/// The top list's PART row, found by its crumb at compile time: a tree
/// without one fails the build.
pub const PART_ROW: u8 = {
    let mut i = 0;
    loop {
        assert!(i < TOP.len(), "no PART row at the top");
        if str_eq(TOP[i].crumb, "PART") && matches!(TOP[i].kind, List(_)) {
            break i as u8;
        }
        i += 1;
    }
};

/// The top list's ORBIT row, found the same way.
#[cfg(feature = "orbit")]
pub const ORBIT_ROW: u8 = {
    let mut i = 0;
    loop {
        assert!(i < TOP.len(), "no ORBIT row at the top");
        if str_eq(TOP[i].crumb, "ORBIT") && matches!(TOP[i].kind, List(_)) {
            break i as u8;
        }
        i += 1;
    }
};

const fn str_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// The row a path of row indices names; the empty path is `ROOT`.
pub fn row_at(path: &[u8]) -> Option<&'static Row> {
    let mut cur = &ROOT;
    for &i in path {
        match cur.kind {
            List(rows) => cur = rows.get(i as usize)?,
            _ => return None,
        }
    }
    Some(cur)
}

/// A list's rows; empty for anything else.
pub fn rows(path: &[u8]) -> &'static [Row] {
    match row_at(path).map(|r| r.kind) {
        Some(List(rows)) => rows,
        _ => &[],
    }
}

/// The PROJECT list's place at the top, and SAVE PROJECT AS's row in it,
/// found at compile time.
pub const SAVE_AS_AT: (u8, u8) = {
    let mut i = 0;
    loop {
        assert!(i < TOP.len(), "no SAVE PROJECT AS under the top");
        if let List(rs) = TOP[i].kind {
            let mut j = 0;
            while j < rs.len() {
                if matches!(rs[j].kind, Kind::Act(Act::SaveProjectAs)) {
                    break;
                }
                j += 1;
            }
            if j < rs.len() {
                break (i as u8, j as u8);
            }
        }
        i += 1;
    }
};

/// The kind of the row `path` names, at compile time.
pub const fn kind_at(path: &[u8]) -> Option<Kind> {
    let mut cur = &ROOT;
    let mut d = 0;
    while d < path.len() {
        match cur.kind {
            List(rows) if (path[d] as usize) < rows.len() => cur = &rows[path[d] as usize],
            _ => return None,
        }
        d += 1;
    }
    Some(cur.kind)
}

/// The path to Screen `s`'s row and its depth; no such row fails the build
/// where a const asks.
pub const fn path_of(s: Screen) -> ([u8; 4], usize) {
    const fn find(
        rows: &'static [Row],
        s: Screen,
        path: [u8; 4],
        d: usize,
    ) -> Option<([u8; 4], usize)> {
        if d == path.len() {
            return None;
        }
        let mut i = 0;
        while i < rows.len() {
            let mut p = path;
            p[d] = i as u8;
            match rows[i].kind {
                Kind::Screen(t) if t as u8 == s as u8 => return Some((p, d + 1)),
                List(rs) => {
                    if let Some(hit) = find(rs, s, p, d + 1) {
                        return Some(hit);
                    }
                }
                _ => {}
            }
            i += 1;
        }
        None
    }
    match find(&TOP, s, [0; 4], 0) {
        Some(hit) => hit,
        None => panic!("a Screen with no row"),
    }
}

/// Each Screen's path, found at compile time.
const SCREEN_PATHS: &[([u8; 4], usize)] = &[
    path_of(Screen::LoadProject),
    path_of(Screen::ManageProjects),
    path_of(Screen::SaveToProj),
    #[cfg(feature = "orbit")]
    path_of(Screen::SceneSaveTo),
    #[cfg(feature = "midi-map")]
    path_of(Screen::MidiMap),
];

/// Screen `s`'s path in the tree.
pub fn screen_path(s: Screen) -> &'static [u8] {
    let (path, depth) = match s {
        Screen::LoadProject => &SCREEN_PATHS[0],
        Screen::ManageProjects => &SCREEN_PATHS[1],
        Screen::SaveToProj => &SCREEN_PATHS[2],
        #[cfg(feature = "orbit")]
        Screen::SceneSaveTo => &SCREEN_PATHS[3],
        #[cfg(feature = "midi-map")]
        Screen::MidiMap => &SCREEN_PATHS[SCREEN_PATHS.len() - 1],
    };
    &path[..*depth]
}

#[cfg(test)]
mod live_snap_tests {
    /// private #323: LIVE SNAP is PART's only with ORBIT, whose chord it snaps to.
    #[test]
    fn live_snap_only_with_orbit() {
        let has = super::PART.iter().any(|r| r.label == "LIVE SNAP");
        assert_eq!(has, cfg!(feature = "orbit"));
    }
}
