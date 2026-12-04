// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! SETTINGS › PART › RANDOMIZE (private #809, ADR 0232): four amounts, as stock
//! PreenFM3's randomizer has, and a seed. Turning any of them rolls the
//! active Part's Sound (`kern::roll`, bank 2's): the same seed, amounts and
//! Sound always roll the same result.
//!
//! Held by the UI, never stored: a session's pick, like a knob's place.

pub mod kern;

use crate::block::{Block, Change, Motion, ParamId, ParamSpec, ValFmt};

/// How far one dimension moves, 0 (OFF: left as it is) to 3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Amount(u8);

impl Amount {
    pub const OFF: Amount = Amount(0);
    pub const MAX: u8 = 3;

    #[optimize(size)]
    pub const fn new(v: u8) -> Self {
        Amount(if v > Self::MAX { Self::MAX } else { v })
    }

    #[optimize(size)]
    pub const fn get(self) -> u8 {
        self.0
    }
}

/// The roll's seed, 0..=255: what the page shows and a turn steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seed(u8);

impl Seed {
    #[optimize(size)]
    pub const fn new(v: u8) -> Self {
        Seed(v)
    }

    #[optimize(size)]
    pub const fn get(self) -> u8 {
        self.0
    }
}

/// What a roll on a DRUM Part rewrites (ADR 0372): the selected pad, or
/// every pad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Pad,
    Kit,
}

/// The page's cells: OSC, ENV, TONE and MOD (stock's OPER, ENV TIME, IM
/// and MODL), then SEED, and on DRUM the TARGET.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Randomize {
    pub osc: Amount,
    pub env: Amount,
    pub tone: Amount,
    pub mods: Amount,
    pub seed: Seed,
    pub target: Target,
}

impl Default for Randomize {
    #[optimize(size)]
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Randomize {
    /// RICH oscillators, ANY envelope, BRIGHT tone, SUBTLE motion.
    pub const DEFAULT: Randomize = Randomize {
        osc: Amount(2),
        env: Amount(3),
        tone: Amount(2),
        mods: Amount(1),
        seed: Seed(0),
        target: Target::Pad,
    };

    pub const OSC: ParamId = ParamId(0);
    pub const ENV: ParamId = ParamId(1);
    pub const TONE: ParamId = ParamId(2);
    pub const MOD: ParamId = ParamId(3);
    pub const SEED: ParamId = ParamId(4);
    /// DRUM only: turning it rolls nothing.
    pub const TARGET: ParamId = ParamId(5);
}

const OSC_NAMES: [&str; 4] = ["OFF", "PURE", "RICH", "WILD"];
/// Stock's families: 1 percussive, 2 slow, 3 anything.
const ENV_NAMES: [&str; 4] = ["OFF", "PLUCK", "PAD", "ANY"];
const TONE_NAMES: [&str; 4] = ["OFF", "SOFT", "BRIGHT", "WILD"];
const MOD_NAMES: [&str; 4] = ["OFF", "SUBTLE", "MOVING", "WILD"];
const TARGET_NAMES: [&str; 2] = ["PAD", "KIT"];

#[optimize(size)]
const fn amount(id: u8, label: &'static str, names: &'static [&'static str], d: f32) -> ParamSpec {
    ParamSpec::choice(id, label, ValFmt::Names(names), 3.0, d, Change::Snap)
        .ident(label)
        .glyph(crate::glyph::FocusGlyph::None)
}

pub static RANDOM_SPECS: [ParamSpec; 6] = [
    amount(0, "OSC", &OSC_NAMES, 2.0),
    amount(1, "ENV", &ENV_NAMES, 3.0),
    amount(2, "TONE", &TONE_NAMES, 2.0),
    amount(3, "MOD", &MOD_NAMES, 1.0),
    ParamSpec::stepped(
        4,
        "SEED",
        ValFmt::Int(u8::MAX),
        0.0,
        u8::MAX as f32,
        0.0,
        false,
        Motion::Stepped(Change::Snap),
    )
    .ident("SEED"),
    ParamSpec::choice(
        5,
        "TARGET",
        ValFmt::Names(&TARGET_NAMES),
        1.0,
        0.0,
        Change::Snap,
    )
    .ident("TARGET")
    .glyph(crate::glyph::FocusGlyph::None),
];

impl Block for Randomize {
    #[optimize(size)]
    fn specs(&self) -> &'static [ParamSpec] {
        &RANDOM_SPECS
    }

    #[optimize(size)]
    fn get(&self, id: ParamId) -> f32 {
        match id {
            Self::OSC => self.osc.get() as f32,
            Self::ENV => self.env.get() as f32,
            Self::TONE => self.tone.get() as f32,
            Self::MOD => self.mods.get() as f32,
            Self::SEED => self.seed.get() as f32,
            Self::TARGET => match self.target {
                Target::Pad => 0.0,
                Target::Kit => 1.0,
            },
            _ => 0.0,
        }
    }

    #[optimize(size)]
    fn write(&mut self, id: ParamId, v: f32) {
        let a = Amount::new(v as u8);
        match id {
            Self::OSC => self.osc = a,
            Self::ENV => self.env = a,
            Self::TONE => self.tone = a,
            Self::MOD => self.mods = a,
            Self::SEED => self.seed = Seed::new(v as u8),
            Self::TARGET => {
                self.target = if v >= 1.0 { Target::Kit } else { Target::Pad };
            }
            _ => {}
        }
    }
}

/// The kit as it was when RANDOMIZE's rolls on a DRUM Part began (ADR
/// 0372): every roll starts from it, so every amount back at OFF restores
/// it and SEED browses rolls of one kit. It holds while the kit is still
/// its last roll (its records' CRC then), whatever else is edited; an
/// edit of the kit, or another Part, starts a new one. Never stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KitBase {
    part: crate::project::PartId,
    rolled: crate::project::KitCrc,
    kit: crate::dsp::drum::types::Kit,
}

impl KitBase {
    /// The base for Part `part`, whose kit is `kit` with CRC `now`:
    /// `held`'s if the kit is still its last roll, else `kit` as it is.
    /// Inlined: its one caller is bank 2's (`kern::roll_part`).
    #[inline(always)]
    pub fn take<'a>(
        held: &'a mut Option<KitBase>,
        part: crate::project::PartId,
        now: crate::project::KitCrc,
        kit: &crate::dsp::drum::types::Kit,
    ) -> &'a mut KitBase {
        if held.is_some_and(|base| base.part != part || base.rolled != now) {
            *held = None;
        }
        held.get_or_insert(KitBase {
            part,
            rolled: now,
            kit: *kit,
        })
    }

    #[inline(always)]
    pub fn kit(&self) -> &crate::dsp::drum::types::Kit {
        &self.kit
    }

    /// The kit was rolled to records of CRC `now`: its base's still.
    #[inline(always)]
    pub fn rolled(&mut self, now: crate::project::KitCrc) {
        self.rolled = now;
    }
}
