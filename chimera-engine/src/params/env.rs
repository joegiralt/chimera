// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::block::{Block, Change, DiskCode, ParamId, ParamSpec, Smoothing, ValFmt, apply_code};
use crate::dsp::modulator::{
    EnvForm, EnvSpeed, EnvType, FuncMode, FuncParams, HoldPos, LfoForm, pick,
};

/// One ENV slot's parameters (spec § Data model).
#[derive(Clone, Copy, Debug)]
pub struct EnvParams {
    /// A, D, R and H: positions 0..1 on SPEED's exponential ranges.
    pub attack: f32,
    pub decay: f32,
    pub release: f32,
    pub hold: f32,
    /// S: a level, 0..1.
    pub sustain: f32,
    /// LEVEL destination's stored value; the peak comes from its routes.
    pub level: f32,
    /// Unread and off the pages (private #112).
    pub vel_sens: f32,
    pub env_type: EnvType,
    pub speed: EnvSpeed,
    pub hold_pos: HoldPos,
    /// TIME destination's stored 0.
    pub time: f32,
    /// Envelope B's MODE, FORM, RISE, FALL and SHAPE.
    pub func: FuncParams,
}

impl Default for EnvParams {
    /// Today's times at MED: A 10 ms, D and R 300 ms, S 0.7; H 0.001 ms.
    fn default() -> Self {
        Self {
            attack: 0.189,
            decay: 0.559,
            release: 0.559,
            hold: 0.0,
            sustain: 0.7,
            level: 1.0,
            vel_sens: 0.5,
            env_type: EnvType::A,
            speed: EnvSpeed::Med,
            hold_pos: HoldPos::Ahdsr,
            time: 0.0,
            func: FuncParams::ENV,
        }
    }
}

impl EnvParams {
    pub const ATTACK: ParamId = ParamId(0);
    pub const DECAY: ParamId = ParamId(1);
    pub const SUSTAIN: ParamId = ParamId(2);
    pub const RELEASE: ParamId = ParamId(3);
    pub const LEVEL: ParamId = ParamId(4);
    pub const VEL_SENS: ParamId = ParamId(5);
    pub const HOLD: ParamId = ParamId(6);
    pub const TYPE: ParamId = ParamId(7);
    pub const SPEED: ParamId = ParamId(8);
    pub const HOLD_POS: ParamId = ParamId(9);
    pub const TIME: ParamId = ParamId(10);
    pub const MODE: ParamId = ParamId(11);
    pub const FORM: ParamId = ParamId(12);
    pub const RISE: ParamId = ParamId(13);
    pub const FALL: ParamId = ParamId(14);
    pub const SHAPE: ParamId = ParamId(15);
    /// The three FORMs, one per MODE and each stored on its own, so decoding
    /// never depends on MODE and a MODE's remembered FORM survives a reload.
    /// `FORM` is the live view of the current MODE's.
    pub const FORM_ENV: ParamId = ParamId(16);
    pub const FORM_LFO: ParamId = ParamId(17);
    pub const FORM_BURST: ParamId = ParamId(18);
}

/// Positions and levels, per block. LEVEL and TIME (hidden, primed from the
/// stage cells), RISE, FALL and SHAPE are modulatable.
pub static ENV_SPECS: [ParamSpec; 19] = [
    ParamSpec::continuous(
        0,
        "ATK",
        ValFmt::Uni,
        0.0,
        1.0,
        0.189,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("ATK"),
    ParamSpec::continuous(
        1,
        "DEC",
        ValFmt::Uni,
        0.0,
        1.0,
        0.559,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("DEC"),
    ParamSpec::continuous(
        2,
        "SUS",
        ValFmt::Uni,
        0.0,
        1.0,
        0.7,
        1.0 / 128.0,
        false,
        Smoothing::KNOB,
    )
    .ident("SUS"),
    ParamSpec::continuous(
        3,
        "REL",
        ValFmt::Uni,
        0.0,
        1.0,
        0.559,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("REL"),
    ParamSpec::continuous(
        4,
        "LEVEL",
        ValFmt::Uni,
        0.0,
        1.0,
        1.0,
        1.0 / 128.0,
        true,
        Smoothing::Unheard,
    )
    .ident("LEVEL"),
    ParamSpec::continuous(
        5,
        "VEL",
        ValFmt::Uni,
        0.0,
        1.0,
        0.5,
        1.0 / 128.0,
        false,
        Smoothing::Unheard,
    )
    .ident("VEL"),
    ParamSpec::continuous(
        6,
        "H",
        ValFmt::Uni,
        0.0,
        1.0,
        0.0,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("H"),
    ParamSpec::choice(
        7,
        "TYPE",
        ValFmt::Names(&["A", "B"]),
        1.0,
        0.0,
        Change::Crossfade,
    )
    .ident("TYPE")
    .glyph(crate::glyph::FocusGlyph::None),
    ParamSpec::choice(
        8,
        "SPEED",
        ValFmt::Names(&["FAST", "MED", "SLOW"]),
        2.0,
        1.0,
        Change::Snap,
    )
    .ident("SPEED")
    .glyph(crate::glyph::FocusGlyph::None),
    ParamSpec::choice(
        9,
        "HOLD",
        ValFmt::Names(&["OFF", "AHDSR", "GATE EXT"]),
        2.0,
        1.0,
        Change::Snap,
    )
    .ident("HOLD")
    .glyph(crate::glyph::FocusGlyph::None),
    ParamSpec::continuous(
        10,
        "TIME",
        ValFmt::Bi,
        -1.0,
        1.0,
        0.0,
        2.0 / 128.0,
        true,
        Smoothing::Unheard,
    )
    .ident("TIME"),
    ParamSpec::choice(
        11,
        "MODE",
        ValFmt::Names(&["ENV", "LFO", "BURST"]),
        2.0,
        0.0,
        Change::Crossfade,
    )
    .ident("MODE")
    .glyph(crate::glyph::FocusGlyph::None),
    // Live: the current MODE's FORM slot (16..=18), which is what is stored.
    ParamSpec::choice(
        12,
        "FORM",
        ValFmt::Names(&["AD", "AHR", "CYCLE"]),
        2.0,
        0.0,
        Change::Crossfade,
    )
    .ident("FORM")
    .glyph(crate::glyph::FocusGlyph::None)
    .live(),
    ParamSpec::continuous(
        13,
        "RISE",
        ValFmt::Uni,
        0.0,
        1.0,
        0.206,
        1.0 / 128.0,
        true,
        Smoothing::Own,
    )
    .ident("RISE"),
    ParamSpec::continuous(
        14,
        "FALL",
        ValFmt::Uni,
        0.0,
        1.0,
        0.640,
        1.0 / 128.0,
        true,
        Smoothing::Own,
    )
    .ident("FALL"),
    ParamSpec::continuous(
        15,
        "SHAPE",
        ValFmt::Bi,
        0.0,
        1.0,
        0.5,
        1.0 / 128.0,
        true,
        Smoothing::KNOB,
    )
    .ident("SHAPE")
    .short("SHAP"),
    ParamSpec::choice(
        16,
        "ENV FORM",
        ValFmt::Names(&["AD", "AHR", "CYCLE"]),
        2.0,
        0.0,
        Change::Crossfade,
    )
    .ident("ENV_FORM")
    .glyph(crate::glyph::FocusGlyph::None),
    ParamSpec::choice(
        17,
        "LFO FORM",
        ValFmt::Names(&["FREE", "SYNC", "LFV"]),
        2.0,
        0.0,
        Change::Crossfade,
    )
    .ident("LFO_FORM")
    .glyph(crate::glyph::FocusGlyph::None),
    ParamSpec::choice(
        18,
        "BRST FORM",
        ValFmt::Names(&["AD", "AHR", "CYCLE"]),
        2.0,
        0.0,
        Change::Crossfade,
    )
    .ident("BRST_FORM")
    .glyph(crate::glyph::FocusGlyph::None),
];

impl Block for EnvParams {
    fn specs(&self) -> &'static [ParamSpec] {
        &ENV_SPECS
    }

    #[inline(never)]
    fn get(&self, id: ParamId) -> f32 {
        match id {
            Self::ATTACK => self.attack,
            Self::DECAY => self.decay,
            Self::SUSTAIN => self.sustain,
            Self::RELEASE => self.release,
            Self::LEVEL => self.level,
            Self::VEL_SENS => self.vel_sens,
            Self::HOLD => self.hold,
            Self::TYPE => self.env_type as u8 as f32,
            Self::SPEED => self.speed as u8 as f32,
            Self::HOLD_POS => self.hold_pos as u8 as f32,
            Self::TIME => self.time,
            Self::MODE => self.func.mode as u8 as f32,
            Self::FORM => self.func.form_index(),
            Self::RISE => self.func.rise,
            Self::FALL => self.func.fall,
            Self::SHAPE => self.func.shape,
            Self::FORM_ENV => self.func.env_form as u8 as f32,
            Self::FORM_LFO => self.func.lfo_form as u8 as f32,
            Self::FORM_BURST => self.func.burst_form as u8 as f32,
            _ => 0.0,
        }
    }

    #[inline(never)]
    fn write(&mut self, id: ParamId, v: f32) {
        match id {
            Self::ATTACK => self.attack = v,
            Self::DECAY => self.decay = v,
            Self::SUSTAIN => self.sustain = v,
            Self::RELEASE => self.release = v,
            Self::LEVEL => self.level = v,
            Self::VEL_SENS => self.vel_sens = v,
            Self::HOLD => self.hold = v,
            Self::TYPE => self.env_type = pick(&EnvType::ALL, v),
            Self::SPEED => self.speed = pick(&EnvSpeed::ALL, v),
            Self::HOLD_POS => self.hold_pos = pick(&HoldPos::ALL, v),
            Self::TIME => self.time = v,
            Self::MODE => self.func.mode = pick(&FuncMode::ALL, v),
            Self::FORM => self.func.set_form_index(v),
            Self::RISE => self.func.rise = v,
            Self::FALL => self.func.fall = v,
            Self::SHAPE => self.func.shape = v,
            Self::FORM_ENV => self.func.env_form = pick(&EnvForm::ALL, v),
            Self::FORM_LFO => self.func.lfo_form = pick(&LfoForm::ALL, v),
            Self::FORM_BURST => self.func.burst_form = pick(&EnvForm::ALL, v),
            _ => {}
        }
    }

    fn enum_code(&self, id: ParamId) -> Option<u8> {
        match id {
            Self::TYPE => Some(self.env_type.disk_code()),
            Self::SPEED => Some(self.speed.disk_code()),
            Self::HOLD_POS => Some(self.hold_pos.disk_code()),
            Self::MODE => Some(self.func.mode.disk_code()),
            Self::FORM_ENV => Some(self.func.env_form.disk_code()),
            Self::FORM_LFO => Some(self.func.lfo_form.disk_code()),
            Self::FORM_BURST => Some(self.func.burst_form.disk_code()),
            _ => None,
        }
    }

    fn enum_ident(&self, id: ParamId) -> Option<&'static str> {
        match id {
            Self::TYPE => Some(self.env_type.disk_ident()),
            Self::SPEED => Some(self.speed.disk_ident()),
            Self::HOLD_POS => Some(self.hold_pos.disk_ident()),
            Self::MODE => Some(self.func.mode.disk_ident()),
            Self::FORM_ENV => Some(self.func.env_form.disk_ident()),
            Self::FORM_LFO => Some(self.func.lfo_form.disk_ident()),
            Self::FORM_BURST => Some(self.func.burst_form.disk_ident()),
            _ => None,
        }
    }

    fn set_enum_code(&mut self, id: ParamId, code: u8) -> bool {
        match id {
            Self::TYPE => apply_code(EnvType::from_disk_code(code), |t| self.env_type = t),
            Self::SPEED => apply_code(EnvSpeed::from_disk_code(code), |s| self.speed = s),
            Self::HOLD_POS => apply_code(HoldPos::from_disk_code(code), |h| self.hold_pos = h),
            Self::MODE => apply_code(FuncMode::from_disk_code(code), |m| self.func.mode = m),
            Self::FORM_ENV => apply_code(EnvForm::from_disk_code(code), |f| self.func.env_form = f),
            Self::FORM_LFO => apply_code(LfoForm::from_disk_code(code), |f| self.func.lfo_form = f),
            Self::FORM_BURST => {
                apply_code(EnvForm::from_disk_code(code), |f| self.func.burst_form = f)
            }
            _ => false,
        }
    }
}
