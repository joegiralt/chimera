// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The TONE and TMOD blocks' spec tables. CUTOFF, RESO, LEVEL, PAN and
//! FINE are modulatable; every PRISM value is carried by the tone's own
//! per-sample ramps (`Smoothing::Own`), not the Part's knobs.

use super::{FILTER_MODE_NAMES, LFO_SHAPE_NAMES, WAVE_IDENTS};
use crate::block::{Change, Motion, OFF_ON, ParamSpec, Smoothing, ValFmt};
use crate::dsp::filter::CUTOFF_OCTAVES;
use crate::dsp::modulator::law::{CUTOFF_HZ, Law};
use crate::glyph::FocusGlyph;

/// Moved by the tone's own ramps or envelopes.
const OWN: Motion = Motion::Continuous(Smoothing::Own);
/// Heard from the next note.
const NOTE: Motion = Motion::Stepped(Change::NoteOn);
/// Heard from the next note, too many steps for a CC's bins.
const NOTE_WIDE: Motion = Motion::Continuous(Smoothing::NoteOn);

/// A `time_s` byte.
const fn time(id: u8, label: &'static str, ident: &'static str, default: f32) -> ParamSpec {
    ParamSpec::stepped(id, label, ValFmt::Int(127), 0.0, 127.0, default, false, OWN).ident(ident)
}

/// A level, 0..=127.
const fn level(id: u8, label: &'static str, ident: &'static str, default: f32) -> ParamSpec {
    ParamSpec::stepped(id, label, ValFmt::Int(127), 0.0, 127.0, default, false, OWN).ident(ident)
}

/// A depth or offset of ±`lim`, centred.
const fn signed(
    id: u8,
    label: &'static str,
    ident: &'static str,
    lim: u8,
    span: f32,
    motion: Motion,
) -> ParamSpec {
    ParamSpec::stepped(
        id,
        label,
        ValFmt::Signed(lim),
        -span,
        span,
        0.0,
        false,
        motion,
    )
    .ident(ident)
}

const fn switch(id: u8, label: &'static str, ident: &'static str, default: f32) -> ParamSpec {
    ParamSpec::choice(
        id,
        label,
        ValFmt::Names(&OFF_ON),
        1.0,
        default,
        Change::NoteOn,
    )
    .ident(ident)
    .glyph(FocusGlyph::Switch)
}

pub static PRISM_TONE_SPECS: [ParamSpec; 22] = [
    switch(0, "ON", "T_ON", 0.0),
    ParamSpec::choice(
        1,
        "WAVE",
        ValFmt::Names(&WAVE_IDENTS),
        25.0,
        9.0,
        Change::NoteOn,
    )
    .ident("T_WAVE")
    .glyph(FocusGlyph::Wave),
    ParamSpec::stepped(2, "LOW", ValFmt::Int(127), 0.0, 127.0, 0.0, false, NOTE).ident("T_LOW"),
    ParamSpec::stepped(3, "HIGH", ValFmt::Int(127), 0.0, 127.0, 127.0, false, NOTE).ident("T_HIGH"),
    ParamSpec::stepped(4, "LEVEL", ValFmt::Int(127), 0.0, 127.0, 127.0, true, OWN)
        .ident("T_LEVEL")
        .glyph(FocusGlyph::LevelBar),
    ParamSpec::stepped(5, "PAN", ValFmt::Pan, -64.0, 63.0, 0.0, true, OWN).ident("T_PAN"),
    signed(
        6,
        "COARSE",
        "T_COARSE",
        48,
        48.0,
        Motion::Stepped(Change::Snap),
    ),
    ParamSpec::stepped(7, "FINE", ValFmt::Signed(50), -50.0, 50.0, 0.0, true, OWN).ident("T_FINE"),
    ParamSpec::stepped(
        8,
        "KEYF",
        ValFmt::Int(200),
        0.0,
        200.0,
        100.0,
        false,
        NOTE_WIDE,
    )
    .ident("T_KEYF"),
    ParamSpec::stepped(9, "RAND", ValFmt::Int(100), 0.0, 100.0, 0.0, false, NOTE).ident("T_RAND"),
    ParamSpec::choice(
        10,
        "F.MODE",
        ValFmt::Names(&FILTER_MODE_NAMES),
        3.0,
        0.0,
        Change::Snap,
    )
    .ident("T_FMODE")
    .glyph(FocusGlyph::None),
    ParamSpec::continuous(
        11,
        "CUTOFF",
        ValFmt::Law(Law::Cutoff),
        CUTOFF_HZ.min,
        20_000.0,
        20_000.0,
        0.0,
        true,
        Smoothing::Own,
    )
    .ticks_per_octave(24.0)
    .ident("T_CUTOFF")
    .octaves(CUTOFF_OCTAVES)
    .short("CUT"),
    ParamSpec::stepped(12, "RESO", ValFmt::Int(100), 0.0, 100.0, 0.0, true, OWN).ident("T_RESO"),
    signed(13, "F.KEYF", "T_FKEYF", 100, 100.0, OWN),
    signed(14, "F.VEL", "T_FVEL", 120, 120.0, NOTE_WIDE),
    signed(15, "F.ENV", "T_FENV", 120, 120.0, OWN),
    time(16, "A.ATK", "T_AATK", 0.0),
    time(17, "A.DEC", "T_ADEC", 0.0),
    level(18, "A.SUS", "T_ASUS", 127.0),
    time(19, "A.REL", "T_AREL", 66.0),
    ParamSpec::stepped(20, "A.VEL", ValFmt::Int(100), 0.0, 100.0, 50.0, false, NOTE)
        .ident("T_AVEL"),
    signed(21, "A.KEYB", "T_AKEYB", 12, 12.0, NOTE),
];

/// An LFO's eight params from id `first`.
macro_rules! lfo_specs {
    ($first:expr, $lfo:literal) => {
        [
            ParamSpec::choice(
                $first,
                concat!($lfo, " SHAPE"),
                ValFmt::Names(&LFO_SHAPE_NAMES),
                4.0,
                0.0,
                Change::Snap,
            )
            .ident(concat!($lfo, "_SHAPE"))
            .glyph(FocusGlyph::None),
            ParamSpec::stepped(
                $first + 1,
                concat!($lfo, " RATE"),
                ValFmt::Int(127),
                0.0,
                127.0,
                93.0,
                false,
                OWN,
            )
            .ident(concat!($lfo, "_RATE")),
            time(
                $first + 2,
                concat!($lfo, " DELAY"),
                concat!($lfo, "_DELAY"),
                0.0,
            ),
            time(
                $first + 3,
                concat!($lfo, " FADE"),
                concat!($lfo, "_FADE"),
                0.0,
            ),
            switch(
                $first + 4,
                concat!($lfo, " KEYTRIG"),
                concat!($lfo, "_KEYTRIG"),
                1.0,
            ),
            signed(
                $first + 5,
                concat!($lfo, " PITCH"),
                concat!($lfo, "_PITCH"),
                100,
                100.0,
                OWN,
            ),
            signed(
                $first + 6,
                concat!($lfo, " FILTER"),
                concat!($lfo, "_FILTER"),
                120,
                120.0,
                OWN,
            ),
            signed(
                $first + 7,
                concat!($lfo, " AMP"),
                concat!($lfo, "_AMP"),
                100,
                100.0,
                OWN,
            ),
        ]
    };
}

const LFO1: [ParamSpec; 8] = lfo_specs!(10, "L1");
const LFO2: [ParamSpec; 8] = lfo_specs!(18, "L2");

pub static PRISM_MOD_SPECS: [ParamSpec; 26] = [
    signed(0, "P.START", "P_START", 100, 100.0, OWN),
    time(1, "P.T1", "P_T1", 0.0),
    signed(2, "P.MID", "P_MID", 100, 100.0, OWN),
    time(3, "P.T2", "P_T2", 0.0),
    time(4, "P.T3", "P_T3", 0.0),
    signed(5, "P.DEPTH", "P_DEPTH", 100, 100.0, OWN),
    time(6, "F.ATK", "F_ATK", 0.0),
    time(7, "F.DEC", "F_DEC", 72.0),
    level(8, "F.SUS", "F_SUS", 0.0),
    time(9, "F.REL", "F_REL", 66.0),
    LFO1[0],
    LFO1[1],
    LFO1[2],
    LFO1[3],
    LFO1[4],
    LFO1[5],
    LFO1[6],
    LFO1[7],
    LFO2[0],
    LFO2[1],
    LFO2[2],
    LFO2[3],
    LFO2[4],
    LFO2[5],
    LFO2[6],
    LFO2[7],
];
