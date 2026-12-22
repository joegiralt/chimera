// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::noise::{KIND_NAMES, NoiseKind};
use super::osc;
use crate::block::{
    Block, Change, DiskCode, Motion, ParamId, ParamSpec, Smoothing, ValFmt, apply_code,
};
use crate::glyph::{FocusGlyph, VaGlyph, VaOsc};

/// How the two oscillators combine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum VaMode {
    #[default]
    Mix = 0,
    Sync = 1,
    Ring = 2,
    Xor = 3,
    Bits = 4,
    /// OSC 2 frequency-modulates OSC 1 linearly, through zero (private #601).
    Fm = 5,
    /// OSC 2 scales OSC 1, unipolar to BLEND 85, then on into ring at 127
    /// (private #603, private #675, ADR 0176).
    Am = 6,
    /// The larger of the two oscillators, its kinks rounded (private #605).
    Max = 7,
    /// Each oscillator loops back on its own frequency (private #613).
    LoopFm = 8,
    /// OSC 2's read reverses at OSC 1's wraps: mirrored sync (private #604).
    SoftSync = 9,
    /// OSC 2 phase-modulates OSC 1, a CZ-like phase distortion (private #602).
    Phase = 10,
}

impl VaMode {
    pub const ALL: [VaMode; 11] = [
        VaMode::Mix,
        VaMode::Sync,
        VaMode::Ring,
        VaMode::Xor,
        VaMode::Bits,
        VaMode::Fm,
        VaMode::Am,
        VaMode::Max,
        VaMode::LoopFm,
        VaMode::SoftSync,
        VaMode::Phase,
    ];

    /// Whether this MODE's oscillators are `osc::door`'s, which with
    /// `bank2` play only while bank 2 is open (ADR 0163).
    pub const fn in_bank2(self) -> bool {
        matches!(
            self,
            VaMode::Fm | VaMode::LoopFm | VaMode::SoftSync | VaMode::Phase
        )
    }
}

/// MODE's names, in `VaMode`'s order (display only; the long words read
/// small beside the scope, `Layout::SmallBeside`).
pub const MODE_NAMES: [&str; 11] = [
    "MIX",
    "SYNC",
    "RING",
    "XOR",
    "BITS",
    "FM",
    "AM",
    "MAX",
    "LOOPFM",
    "SOFT SYNC",
    "PHASE",
];

impl DiskCode for VaMode {
    fn disk_code(self) -> u8 {
        match self {
            VaMode::Mix => 0,
            VaMode::Sync => 1,
            VaMode::Ring => 2,
            VaMode::Xor => 3,
            VaMode::Bits => 4,
            VaMode::Fm => 5,
            VaMode::Am => 6,
            VaMode::Max => 7,
            VaMode::LoopFm => 8,
            VaMode::SoftSync => 9,
            VaMode::Phase => 10,
        }
    }

    fn disk_ident(self) -> &'static str {
        match self {
            VaMode::Mix => "MIX",
            VaMode::Sync => "SYNC",
            VaMode::Ring => "RING",
            VaMode::Xor => "XOR",
            VaMode::Bits => "BITS",
            VaMode::Fm => "FM",
            VaMode::Am => "AM",
            VaMode::Max => "MAX",
            VaMode::LoopFm => "LOOPFM",
            VaMode::SoftSync => "SOFTSYNC",
            VaMode::Phase => "PHASE",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        match c {
            0 => Some(VaMode::Mix),
            1 => Some(VaMode::Sync),
            2 => Some(VaMode::Ring),
            3 => Some(VaMode::Xor),
            4 => Some(VaMode::Bits),
            5 => Some(VaMode::Fm),
            6 => Some(VaMode::Am),
            7 => Some(VaMode::Max),
            8 => Some(VaMode::LoopFm),
            9 => Some(VaMode::SoftSync),
            10 => Some(VaMode::Phase),
            _ => None,
        }
    }
}

/// The VA Sound's parameters; each pair is OSC 1's, then OSC 2's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VaParams {
    pub wave: [f32; 2],
    pub shape: [f32; 2],
    pub coarse: [i8; 2],
    /// Cents.
    pub fine: [f32; 2],
    pub mode: VaMode,
    pub amount: f32,
    pub sub: f32,
    pub stability: f32,
    /// NOISE's colour and LEVEL (ADR 0197).
    pub noise_kind: NoiseKind,
    pub noise: f32,
}

/// The format's neutral (ADR 0087): a saved Sound omits what is neutral.
impl Default for VaParams {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl VaParams {
    /// The default; another engine's Sound reads it (ADR 0413).
    pub const DEFAULT: Self = Self {
        wave: [osc::SAW_ANCHOR.get(); 2],
        shape: [0.0; 2],
        coarse: [0; 2],
        fine: [0.0; 2],
        mode: VaMode::Mix,
        amount: 0.5,
        sub: 0.0,
        stability: 1.0,
        noise_kind: NoiseKind::White,
        noise: 0.0,
    };

    pub const WAVE1: ParamId = ParamId(0);
    pub const WAVE2: ParamId = ParamId(1);
    pub const MODE: ParamId = ParamId(2);
    pub const AMOUNT: ParamId = ParamId(3);
    pub const SUB: ParamId = ParamId(4);
    pub const STAB: ParamId = ParamId(5);
    pub const CRSE1: ParamId = ParamId(6);
    pub const FINE1: ParamId = ParamId(7);
    pub const SHAPE1: ParamId = ParamId(8);
    pub const CRSE2: ParamId = ParamId(9);
    pub const FINE2: ParamId = ParamId(10);
    pub const SHAPE2: ParamId = ParamId(11);
    pub const NOISE_KIND: ParamId = ParamId(12);
    pub const NOISE: ParamId = ParamId(13);
}

const fn uni(id: u8, label: &'static str, ident: &'static str, default: f32) -> ParamSpec {
    ParamSpec::continuous(
        id,
        label,
        ValFmt::Uni,
        0.0,
        1.0,
        default,
        1.0 / 128.0,
        true,
        Smoothing::KNOB,
    )
    .ident(ident)
}

const fn coarse(id: u8, label: &'static str, short: &'static str) -> ParamSpec {
    ParamSpec::stepped(
        id,
        label,
        ValFmt::Signed(24),
        -24.0,
        24.0,
        0.0,
        true,
        Motion::Stepped(Change::Snap),
    )
    .ident(label)
    .short(short)
    .semitones(24.0)
}

const fn fine(id: u8, label: &'static str, short: &'static str) -> ParamSpec {
    ParamSpec::stepped(
        id,
        label,
        ValFmt::Signed(100),
        -100.0,
        100.0,
        0.0,
        true,
        Motion::Continuous(Smoothing::KNOB),
    )
    .ident(label)
    .short(short)
    .cents(100.0)
}

pub static VA_SPECS: [ParamSpec; 14] = [
    uni(0, "WAVE1", "WAVE1", osc::SAW_ANCHOR.get())
        .short("WV1")
        .glyph(FocusGlyph::Va(VaGlyph::Wave(VaOsc::One))),
    uni(1, "WAVE2", "WAVE2", osc::SAW_ANCHOR.get())
        .short("WV2")
        .glyph(FocusGlyph::Va(VaGlyph::Wave(VaOsc::Two))),
    ParamSpec::choice(
        2,
        "MODE",
        ValFmt::Names(&MODE_NAMES),
        10.0,
        0.0,
        Change::Crossfade,
    )
    .ident("MODE")
    .glyph(FocusGlyph::Va(VaGlyph::Mode)),
    uni(3, "AMNT", "AMOUNT", 0.5).glyph(FocusGlyph::Va(VaGlyph::Blend)),
    uni(4, "SUB", "SUB", 0.0).glyph(FocusGlyph::LevelBar),
    uni(5, "STAB", "STAB", 1.0).glyph(FocusGlyph::Stability),
    coarse(6, "CRSE1", "CR1"),
    fine(7, "FINE1", "FN1"),
    // SHAPE draws the wave it makes at its oscillator's WAVE (private #980).
    uni(8, "SHAPE1", "SHAPE1", 0.0)
        .short("SH1")
        .glyph(FocusGlyph::Va(VaGlyph::Wave(VaOsc::One))),
    coarse(9, "CRSE2", "CR2"),
    fine(10, "FINE2", "FN2"),
    uni(11, "SHAPE2", "SHAPE2", 0.0)
        .short("SH2")
        .glyph(FocusGlyph::Va(VaGlyph::Wave(VaOsc::Two))),
    ParamSpec::choice(
        12,
        "KIND",
        ValFmt::Names(&KIND_NAMES),
        3.0,
        0.0,
        Change::Snap,
    )
    .ident("NOISEKIND")
    .glyph(FocusGlyph::None),
    uni(13, "NOISE", "NOISE", 0.0).glyph(FocusGlyph::LevelBar),
];

impl Block for VaParams {
    fn specs(&self) -> &'static [ParamSpec] {
        &VA_SPECS
    }

    fn get(&self, id: ParamId) -> f32 {
        match id {
            Self::WAVE1 => self.wave[0],
            Self::WAVE2 => self.wave[1],
            Self::MODE => self.mode.disk_code() as f32,
            Self::AMOUNT => self.amount,
            Self::SUB => self.sub,
            Self::STAB => self.stability,
            Self::CRSE1 => self.coarse[0] as f32,
            Self::FINE1 => self.fine[0],
            Self::SHAPE1 => self.shape[0],
            Self::CRSE2 => self.coarse[1] as f32,
            Self::FINE2 => self.fine[1],
            Self::SHAPE2 => self.shape[1],
            Self::NOISE_KIND => self.noise_kind.disk_code() as f32,
            Self::NOISE => self.noise,
            _ => 0.0,
        }
    }

    fn write(&mut self, id: ParamId, v: f32) {
        // A modulated CRSE is stepped; NaN casts to 0, and `as` saturates the
        // far ends before the clamp.
        let semis = || (libm::roundf(v) as i8).clamp(-24, 24);
        match id {
            Self::WAVE1 => self.wave[0] = v,
            Self::WAVE2 => self.wave[1] = v,
            Self::MODE => self.mode = VaMode::from_disk_code(v as u8).unwrap_or_default(),
            Self::AMOUNT => self.amount = v,
            Self::SUB => self.sub = v,
            Self::STAB => self.stability = v,
            Self::CRSE1 => self.coarse[0] = semis(),
            Self::FINE1 => self.fine[0] = v,
            Self::SHAPE1 => self.shape[0] = v,
            Self::CRSE2 => self.coarse[1] = semis(),
            Self::FINE2 => self.fine[1] = v,
            Self::SHAPE2 => self.shape[1] = v,
            Self::NOISE_KIND => {
                self.noise_kind = NoiseKind::from_disk_code(v as u8).unwrap_or_default()
            }
            Self::NOISE => self.noise = v,
            _ => {}
        }
    }

    fn enum_code(&self, id: ParamId) -> Option<u8> {
        match id {
            Self::MODE => Some(self.mode.disk_code()),
            Self::NOISE_KIND => Some(self.noise_kind.disk_code()),
            _ => None,
        }
    }

    fn enum_ident(&self, id: ParamId) -> Option<&'static str> {
        match id {
            Self::MODE => Some(self.mode.disk_ident()),
            Self::NOISE_KIND => Some(self.noise_kind.disk_ident()),
            _ => None,
        }
    }

    fn set_enum_code(&mut self, id: ParamId, code: u8) -> bool {
        match id {
            Self::MODE => apply_code(VaMode::from_disk_code(code), |m| self.mode = m),
            Self::NOISE_KIND => {
                apply_code(NoiseKind::from_disk_code(code), |k| self.noise_kind = k)
            }
            _ => false,
        }
    }
}
