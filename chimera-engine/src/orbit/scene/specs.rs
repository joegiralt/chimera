// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::chords::{Bars, ScaleKind};
use super::super::clock::Bpm;
use super::super::ring::{NoteMode, Range, SnapTo};
use super::super::walk::Walk;
use crate::block::{Change, Motion, OFF_ON, ParamSpec, ValFmt};
use crate::dsp::modulator::law::Law;
use crate::glyph::FocusGlyph;

pub(super) const MAX_STEPS: usize = super::MAX_STEPS as usize;

/// The theory's names for the named scales, in `ScaleKind`'s order, then
/// CUSTOM.
const SCALE_NAMES: [&str; 11] = {
    let mut n = ["CUSTOM"; 11];
    let mut i = 0;
    while i < chimera_theory::SCALE_NAMES.len() {
        n[i] = chimera_theory::SCALE_NAMES[i];
        i += 1;
    }
    n
};
const RANGE_NAMES: [&str; 4] = ["0", "1", "2", "3"];
const SNAP_NAMES: [&str; 2] = ["SCALE", "CHORD"];
const MODE_NAMES: [&str; 2] = ["STEP", "POOL"];
/// PING-PONG as `PING-PG`: a cell holds no more.
const WALK_NAMES: [&str; 4] = ["UP", "DOWN", "RANDOM", "PING-PG"];

const _: () = assert!(SCALE_NAMES.len() == ScaleKind::ALL.len());
const _: () = assert!(RANGE_NAMES.len() == Range::ALL.len());
const _: () = assert!(SNAP_NAMES.len() == SnapTo::ALL.len());
const _: () = assert!(MODE_NAMES.len() == NoteMode::ALL.len());
const _: () = assert!(WALK_NAMES.len() == Walk::ALL.len());

impl ScaleKind {
    /// As SCALE shows it: `MINOR`, `HARM MIN`.
    pub const fn name(self) -> &'static str {
        SCALE_NAMES[self as usize]
    }
}

const PCT: ValFmt = ValFmt::Law(Law::Pct);

/// ORBIT's params are the project's, never a voice's: none modulatable.
/// STEPS, BARS and SEGS hold their count less one, shown one-based.
pub static RING_SPECS: [ParamSpec; 15] = [
    ParamSpec::stepped(
        0,
        "STEPS",
        ValFmt::OneBased(31),
        0.0,
        31.0,
        15.0,
        false,
        Motion::Stepped(Change::NoteOn),
    )
    .ident("STEPS"),
    ParamSpec::stepped(
        1,
        "HITS",
        ValFmt::Int(32),
        0.0,
        32.0,
        4.0,
        false,
        Motion::Stepped(Change::NoteOn),
    )
    .ident("HITS"),
    ParamSpec::stepped(
        2,
        "ROTATE",
        ValFmt::Int(31),
        0.0,
        31.0,
        0.0,
        false,
        Motion::Stepped(Change::NoteOn),
    )
    .ident("ROTATE"),
    ParamSpec::stepped(
        3,
        "CHANCE",
        PCT,
        0.0,
        100.0,
        100.0,
        false,
        Motion::Stepped(Change::NoteOn),
    )
    .ident("CHANCE"),
    ParamSpec::stepped(
        4,
        "MUTATE",
        PCT,
        0.0,
        100.0,
        0.0,
        false,
        Motion::Stepped(Change::NoteOn),
    )
    .ident("MUTATE"),
    ParamSpec::stepped(
        5,
        "MUTE",
        ValFmt::Names(&OFF_ON),
        0.0,
        1.0,
        0.0,
        false,
        Motion::Stepped(Change::NoteOn),
    )
    .ident("MUTE")
    .glyph(FocusGlyph::Switch),
    ParamSpec::stepped(
        6,
        "GATE",
        PCT,
        0.0,
        100.0,
        50.0,
        false,
        Motion::Stepped(Change::NoteOn),
    )
    .ident("GATE"),
    ParamSpec::stepped(
        7,
        "VEL",
        ValFmt::OneBased(126),
        1.0,
        127.0,
        100.0,
        false,
        Motion::Stepped(Change::NoteOn),
    )
    .ident("VEL"),
    ParamSpec::stepped(
        8,
        "ACCENT",
        ValFmt::Int(32),
        0.0,
        32.0,
        0.0,
        false,
        Motion::Stepped(Change::NoteOn),
    )
    .ident("ACCENT"),
    ParamSpec::stepped(
        9,
        "OCTAVE",
        ValFmt::Int(8),
        0.0,
        8.0,
        4.0,
        false,
        Motion::Stepped(Change::NoteOn),
    )
    .ident("OCTAVE"),
    ParamSpec::choice(
        10,
        "RANGE",
        ValFmt::Names(&RANGE_NAMES),
        3.0,
        0.0,
        Change::NoteOn,
    )
    .ident("RANGE"),
    ParamSpec::choice(
        11,
        "SNAP",
        ValFmt::Names(&SNAP_NAMES),
        1.0,
        0.0,
        Change::NoteOn,
    )
    .ident("SNAP")
    .glyph(FocusGlyph::None),
    ParamSpec::choice(
        12,
        "MODE",
        ValFmt::Names(&MODE_NAMES),
        1.0,
        1.0,
        Change::NoteOn,
    )
    .ident("MODE")
    .glyph(FocusGlyph::None),
    ParamSpec::choice(
        13,
        "WALK",
        ValFmt::Names(&WALK_NAMES),
        3.0,
        0.0,
        Change::NoteOn,
    )
    .ident("WALK")
    .glyph(FocusGlyph::None),
    ParamSpec::stepped(
        14,
        "TARGET",
        ValFmt::OneBased(5),
        0.0,
        5.0,
        0.0,
        false,
        Motion::Stepped(Change::NoteOn),
    )
    .ident("TARGET"),
];

pub static CHORD_SPECS: [ParamSpec; 4] = [
    ParamSpec::choice(
        0,
        "KEY",
        ValFmt::Names(&chimera_theory::PITCH_NAMES),
        11.0,
        0.0,
        Change::NoteOn,
    )
    .ident("KEY")
    .glyph(FocusGlyph::None),
    ParamSpec::choice(
        1,
        "SCALE",
        ValFmt::Names(&SCALE_NAMES),
        10.0,
        0.0,
        Change::NoteOn,
    )
    .ident("SCALE")
    .glyph(FocusGlyph::None),
    ParamSpec::stepped(
        2,
        "BARS",
        ValFmt::OneBased(Bars::MAX - 1),
        0.0,
        (Bars::MAX - 1) as f32,
        0.0,
        false,
        Motion::Stepped(Change::NoteOn),
    )
    .ident("BARS"),
    ParamSpec::stepped(
        3,
        "SEGS",
        ValFmt::OneBased(7),
        0.0,
        7.0,
        0.0,
        false,
        Motion::Stepped(Change::NoteOn),
    )
    .ident("SEGS"),
];

pub static TEMPO_SPECS: [ParamSpec; 1] = [ParamSpec::stepped(
    0,
    "BPM",
    ValFmt::Bpm,
    Bpm::MIN as f32,
    Bpm::MAX as f32,
    Bpm::DEFAULT.get() as f32,
    false,
    Motion::Stepped(Change::Snap),
)
.ident("BPM")];

/// `v`'s place in `all`, as a param value.
pub(super) fn index_of<T: PartialEq>(all: &[T], v: &T) -> f32 {
    all.iter().position(|x| x == v).unwrap_or(0) as f32
}
