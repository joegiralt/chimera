// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::block::{
    Block, Change, DiskCode, Motion, ParamId, ParamSpec, Smoothing, ValFmt, apply_code,
};

/// What a note that steals a sounding voice of its own Part and model
/// does to it (private #254, ADR 0065).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Steal {
    /// Cut: the note strikes at its own pitch, as a fresh note.
    #[default]
    Cut,
    /// The ring glides to the new note's pitch over GLIDE TIME, struck anew
    /// on the way, as a Prophet's glide.
    Glide,
}

pub const STEAL_NAMES: [&str; 2] = ["CUT", "GLIDE"];

impl DiskCode for Steal {
    fn disk_code(self) -> u8 {
        match self {
            Steal::Cut => 0,
            Steal::Glide => 1,
        }
    }

    fn disk_ident(self) -> &'static str {
        match self {
            Steal::Cut => "CUT",
            Steal::Glide => "GLIDE",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        match c {
            0 => Some(Steal::Cut),
            1 => Some(Steal::Glide),
            _ => None,
        }
    }
}

/// How PITCH's cell steps (spec § 2 Machines; CHOMPI's varispeed steps,
/// ideas only, ADR 0093): by semitones, or MUSICAL by fifths and fourths,
/// two clicks an octave. Every engine; the step only, never the sound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Snap {
    #[default]
    Chromatic,
    Musical,
}

/// On screen: CHROMATIC doesn't fit the focus band.
pub const SNAP_NAMES: [&str; 2] = ["CHROMA", "MUSICAL"];

impl DiskCode for Snap {
    fn disk_code(self) -> u8 {
        match self {
            Snap::Chromatic => 0,
            Snap::Musical => 1,
        }
    }

    fn disk_ident(self) -> &'static str {
        match self {
            Snap::Chromatic => "CHROMATIC",
            Snap::Musical => "MUSICAL",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        match c {
            0 => Some(Snap::Chromatic),
            1 => Some(Snap::Musical),
            _ => None,
        }
    }
}

/// MUSICAL's ladder, semitones: a fifth, a fourth, a fifth, a fourth.
pub const MUSICAL_LADDER: [f32; 9] = [-24.0, -19.0, -12.0, -7.0, 0.0, 7.0, 12.0, 19.0, 24.0];

/// One MUSICAL click from `st` up (`dir` > 0) or down: the next rung past
/// it, so a value off the ladder steps to its neighbour; at an end, the
/// end.
pub fn musical_step(st: f32, dir: i8) -> f32 {
    if dir > 0 {
        MUSICAL_LADDER.into_iter().find(|&r| r > st).unwrap_or(24.0)
    } else if dir < 0 {
        MUSICAL_LADDER
            .into_iter()
            .rev()
            .find(|&r| r < st)
            .unwrap_or(-24.0)
    } else {
        st
    }
}

/// The voice's pitch (ADR 0042): its offset, one block for every engine,
/// so a route to it survives an engine switch; and how a steal moves it
/// (private #254).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchParams {
    /// Semitones, −24..=24; a modulated copy stays fractional.
    pub pitch: f32,
    /// Cents, −100..=100.
    pub fine: f32,
    pub steal: Steal,
    /// GLIDE TIME's slider position, 0..1 on `law::GLIDE_TIME`.
    pub glide_time: f32,
    pub snap: Snap,
}

/// GLIDE TIME's position at 150 ms.
pub const INIT_GLIDE_TIME: f32 = 0.659_215_8;

impl Default for PitchParams {
    fn default() -> Self {
        Self {
            pitch: 0.0,
            fine: 0.0,
            steal: Steal::Cut,
            glide_time: INIT_GLIDE_TIME,
            snap: Snap::Chromatic,
        }
    }
}

impl PitchParams {
    pub const PITCH: ParamId = ParamId(0);
    pub const FINE: ParamId = ParamId(1);
    pub const STEAL: ParamId = ParamId(2);
    pub const GLIDE_TIME: ParamId = ParamId(3);
    pub const SNAP: ParamId = ParamId(4);

    /// The whole offset in semitones.
    pub fn semitones(&self) -> f32 {
        self.pitch + self.fine / 100.0
    }

    /// The frequency ratio, exactly 1 at no offset (no maths: the goldens);
    /// `fast_exp2`, within 0.1 cent, as it runs every block.
    pub fn ratio(&self) -> f32 {
        Self::ratio_of(self.semitones())
    }

    /// The ratio of `st` semitones.
    pub fn ratio_of(st: f32) -> f32 {
        if st == 0.0 {
            1.0
        } else {
            crate::dsp::fast_exp2(st / 12.0)
        }
    }

    /// GLIDE TIME, seconds.
    pub fn glide_secs(&self) -> f32 {
        crate::dsp::modulator::law::GLIDE_TIME.at(self.glide_time)
    }

    /// A steal's glide, as its one-pole's time constant, seconds: GLIDE
    /// TIME is 95 % of the way, three of them. `None` at CUT.
    pub fn steal_glide(&self) -> Option<f32> {
        (self.steal == Steal::Glide).then(|| self.glide_secs() / 3.0)
    }
}

/// PITCH and FINE read by the engine every block; STEAL and GLIDE TIME at
/// a steal.
pub static PITCH_SPECS: [ParamSpec; 5] = [
    ParamSpec::stepped(
        0,
        "PITCH",
        ValFmt::Signed(24),
        -24.0,
        24.0,
        0.0,
        true,
        Motion::Stepped(Change::Snap),
    )
    .ident("PITCH")
    .semitones(24.0),
    ParamSpec::stepped(
        1,
        "FINE",
        ValFmt::Signed(100),
        -100.0,
        100.0,
        0.0,
        true,
        Motion::Continuous(Smoothing::KNOB),
    )
    .ident("FINE")
    .cents(100.0),
    ParamSpec::choice(
        2,
        "STEAL",
        ValFmt::Names(&STEAL_NAMES),
        1.0,
        0.0,
        Change::NoteOn,
    )
    .ident("STEAL")
    .glyph(crate::glyph::FocusGlyph::None),
    ParamSpec::continuous(
        3,
        "TIME",
        ValFmt::Law(crate::dsp::modulator::law::Law::GlideTime),
        0.0,
        1.0,
        INIT_GLIDE_TIME,
        1.0 / 128.0,
        false,
        Smoothing::NoteOn,
    )
    .ident("GLIDE_TIME"),
    ParamSpec::choice(
        4,
        "SNAP",
        ValFmt::Names(&SNAP_NAMES),
        1.0,
        0.0,
        Change::NoteOn,
    )
    .ident("SNAP")
    .glyph(crate::glyph::FocusGlyph::None),
];

impl Block for PitchParams {
    fn specs(&self) -> &'static [ParamSpec] {
        &PITCH_SPECS
    }

    #[inline(never)]
    fn get(&self, id: ParamId) -> f32 {
        match id {
            Self::PITCH => self.pitch,
            Self::FINE => self.fine,
            Self::STEAL => self.steal as u8 as f32,
            Self::GLIDE_TIME => self.glide_time,
            Self::SNAP => self.snap as u8 as f32,
            _ => 0.0,
        }
    }

    #[inline(never)]
    fn write(&mut self, id: ParamId, v: f32) {
        match id {
            Self::PITCH => self.pitch = v,
            Self::FINE => self.fine = v,
            Self::STEAL => self.steal = if v >= 0.5 { Steal::Glide } else { Steal::Cut },
            Self::GLIDE_TIME => self.glide_time = v,
            Self::SNAP => {
                self.snap = if v >= 0.5 {
                    Snap::Musical
                } else {
                    Snap::Chromatic
                }
            }
            _ => {}
        }
    }

    /// PITCH under MUSICAL steps the ladder (`musical_step`), a rung a
    /// tick; everything else steps by its spec.
    fn nudge(&mut self, id: ParamId, delta: i8) {
        if id == Self::PITCH && self.snap == Snap::Musical {
            let mut st = self.pitch;
            for _ in 0..delta.unsigned_abs() {
                st = musical_step(st, delta.signum());
            }
            self.set(id, st);
        } else if let Some(s) = self.spec(id) {
            self.write(id, s.nudged(self.get(id), delta));
        }
    }

    /// PITCH under MUSICAL keeps its ladder: a rung, however fine.
    #[cfg(feature = "push-encoders")]
    fn ladder(&self, id: ParamId) -> bool {
        id == Self::PITCH && self.snap == Snap::Musical
    }

    fn enum_code(&self, id: ParamId) -> Option<u8> {
        match id {
            Self::STEAL => Some(self.steal.disk_code()),
            Self::SNAP => Some(self.snap.disk_code()),
            _ => None,
        }
    }

    fn enum_ident(&self, id: ParamId) -> Option<&'static str> {
        match id {
            Self::STEAL => Some(self.steal.disk_ident()),
            Self::SNAP => Some(self.snap.disk_ident()),
            _ => None,
        }
    }

    fn set_enum_code(&mut self, id: ParamId, code: u8) -> bool {
        match id {
            Self::STEAL => apply_code(Steal::from_disk_code(code), |s| self.steal = s),
            Self::SNAP => apply_code(Snap::from_disk_code(code), |s| self.snap = s),
            _ => false,
        }
    }
}
