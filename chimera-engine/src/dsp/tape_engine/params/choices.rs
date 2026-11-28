// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::block::DiskCode;

/// WALK's DIRECTION (ADR 0203): once forward, once reversed, around a
/// loop, or back and forth. Discriminants are DIRECTION's values (its
/// screen order); the disk codes are `disk_code`'s, LOOP's and PING's kept
/// from MODE and ONE's (0) retired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Direction {
    Forward = 0,
    Reverse = 1,
    Loop = 2,
    Ping = 3,
}

impl Direction {
    pub const ALL: [Direction; 4] = [
        Direction::Forward,
        Direction::Reverse,
        Direction::Loop,
        Direction::Ping,
    ];

    /// FORWARD and REVERSE play the window once.
    pub const fn once(self) -> bool {
        matches!(self, Direction::Forward | Direction::Reverse)
    }
}

impl DiskCode for Direction {
    fn disk_code(self) -> u8 {
        match self {
            Direction::Loop => 1,
            Direction::Ping => 2,
            Direction::Forward => 3,
            Direction::Reverse => 4,
        }
    }

    fn disk_ident(self) -> &'static str {
        match self {
            Direction::Forward => "FORWARD",
            Direction::Reverse => "REVERSE",
            Direction::Loop => "LOOP",
            Direction::Ping => "PING",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.disk_code() == c)
    }
}

impl Choice for Direction {
    fn from_value(v: f32) -> Option<Self> {
        Self::ALL.get(usize::from(v as u8)).copied()
    }

    fn value(self) -> f32 {
        f32::from(self as u8)
    }
}

/// WALK's DRIFT on its knob's grid, 1/128 a step: a byte, so the block
/// keeps its size (the voice holds a played copy).
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Drift(u8);

/// Shown as its value, as a real param is.
impl core::fmt::Debug for Drift {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.get().fmt(f)
    }
}

impl Drift {
    pub const OFF: Drift = Drift(0);

    /// `v` (0..1) to its nearest step; a NaN is OFF.
    pub fn of(v: f32) -> Drift {
        let v = if v > 0.0 { v.min(1.0) } else { 0.0 };
        Drift(libm::roundf(v * 128.0) as u8)
    }

    /// 0..1.
    pub fn get(self) -> f32 {
        f32::from(self.0) * (1.0 / 128.0)
    }
}

/// WALK's TRON (ADR 0203): the Mellotron M400's tape. ON, a note's tape
/// runs out (LENGTH's, up to 8 s, on FORWARD and REVERSE; 8 s around a
/// loop) and key up lifts the pressure pad through FADE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Tron {
    Off = 0,
    On = 1,
}

impl DiskCode for Tron {
    fn disk_code(self) -> u8 {
        self as u8
    }

    fn disk_ident(self) -> &'static str {
        match self {
            Tron::Off => "OFF",
            Tron::On => "ON",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        match c {
            0 => Some(Tron::Off),
            1 => Some(Tron::On),
            _ => None,
        }
    }
}

impl Tron {
    /// By value.
    pub const ALL: [Tron; 2] = [Tron::Off, Tron::On];
}

impl Choice for Tron {
    fn from_value(v: f32) -> Option<Self> {
        Self::from_disk_code(v as u8)
    }

    fn value(self) -> f32 {
        f32::from(self as u8)
    }
}

/// An enum param's value as the UI and the matrix speak it: its place in
/// the param's names. Every value names one variant, or none.
pub trait Choice: Sized + Copy {
    fn from_value(v: f32) -> Option<Self>;
    fn value(self) -> f32;
}

/// The speed's deviation under TAPE: the capstan's transport (ADR 0053),
/// or CHOMPI's Warble (`warble`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Wow {
    Capstan = 0,
    Warble = 1,
}

impl DiskCode for Wow {
    fn disk_code(self) -> u8 {
        self as u8
    }

    fn disk_ident(self) -> &'static str {
        match self {
            Wow::Capstan => "CAPSTAN",
            Wow::Warble => "WARBLE",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        match c {
            0 => Some(Wow::Capstan),
            1 => Some(Wow::Warble),
            _ => None,
        }
    }
}

impl Choice for Wow {
    fn from_value(v: f32) -> Option<Self> {
        Self::from_disk_code(v as u8)
    }

    fn value(self) -> f32 {
        f32::from(self as u8)
    }
}

/// ONE's RETRIG (private #698): a note on the Part STACKs on its others, or CUTs
/// them (an open hat choked by a closed one, MPC's mute group within a
/// Part) until KIT's choke groups land. A key struck again always cuts its
/// own note (the allocator's re-strike).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Retrig {
    Stack = 0,
    Cut = 1,
}

impl Retrig {
    pub const ALL: [Retrig; 2] = [Retrig::Stack, Retrig::Cut];

    /// The place in `ALL`: a choice cell's value.
    pub const fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(i: usize) -> Option<Retrig> {
        Self::ALL.get(i).copied()
    }
}

impl DiskCode for Retrig {
    fn disk_code(self) -> u8 {
        self as u8
    }

    fn disk_ident(self) -> &'static str {
        match self {
            Retrig::Stack => "STACK",
            Retrig::Cut => "CUT",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        match c {
            0 => Some(Retrig::Stack),
            1 => Some(Retrig::Cut),
            _ => None,
        }
    }
}

impl Choice for Retrig {
    fn from_value(v: f32) -> Option<Self> {
        Self::from_disk_code(v as u8)
    }

    fn value(self) -> f32 {
        f32::from(self as u8)
    }
}

/// SCRUB's KEY (ADR 0205): a key places the finger and plays at ROOT
/// (POSITION), or plays the scrub at its pitch (PITCH).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum KeyMode {
    Position = 0,
    Pitch = 1,
}

impl DiskCode for KeyMode {
    fn disk_code(self) -> u8 {
        self as u8
    }

    fn disk_ident(self) -> &'static str {
        match self {
            KeyMode::Position => "POSITION",
            KeyMode::Pitch => "PITCH",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        match c {
            0 => Some(KeyMode::Position),
            1 => Some(KeyMode::Pitch),
            _ => None,
        }
    }
}

impl Choice for KeyMode {
    fn from_value(v: f32) -> Option<Self> {
        Self::from_disk_code(v as u8)
    }

    fn value(self) -> f32 {
        f32::from(self as u8)
    }
}

/// STRETCH's TYPE (ADR 0204): CLASSIC, the S950 splice in phase with the
/// old grain (MONO) or at the time pointer (POLY), or GRAIN, four grains
/// on the shared core. Codes append: a Sound from before GRAIN is CLASSIC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum StretchType {
    Mono = 0,
    Poly = 1,
    Grain = 2,
}

impl DiskCode for StretchType {
    fn disk_code(self) -> u8 {
        self as u8
    }

    fn disk_ident(self) -> &'static str {
        match self {
            StretchType::Mono => "MONO",
            StretchType::Poly => "POLY",
            StretchType::Grain => "GRAIN",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        STRETCH_TYPES.get(usize::from(c)).copied()
    }
}

/// By code (and so by value): the table, not a match, so TYPE's decoding is data.
const STRETCH_TYPES: [StretchType; 3] = [StretchType::Mono, StretchType::Poly, StretchType::Grain];

impl StretchType {
    /// By value (its code).
    pub const ALL: [StretchType; 3] = STRETCH_TYPES;
}

impl Choice for StretchType {
    fn from_value(v: f32) -> Option<Self> {
        Self::from_disk_code(v as u8)
    }

    fn value(self) -> f32 {
        f32::from(self as u8)
    }
}
