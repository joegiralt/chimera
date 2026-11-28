// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::part_eq::smart::Role;

use super::{
    DENSITY_DEFAULT, DUCK_RELEASE_DEFAULT, RATE_DEFAULT, RevSync, ReverbParams, ReverbType,
};
use crate::block::{Block, Change, DiskCode, ParamId, ParamSpec, Smoothing, ValFmt, apply_code};
use crate::dsp::modulator::law::Law;
use crate::glyph::{CompositeId, FocusGlyph};

/// Every reverb param but the two word choices shows the reverb's
/// composite (ADR 0067, ADR 0085); TYPE and SYNC take NONE.
const REV: FocusGlyph = FocusGlyph::Composite(CompositeId::Reverb);

/// The reverb runs outside `Voice`: nothing is modulatable. Labels are the
/// static ones; each TYPE's panel names its slots (`ui::reverb_panel`).
/// Where the return starts in SMART EQ: behind everything.
pub const WASH_ROLE: Role = Role::Back;

pub static REVERB_SPECS: [ParamSpec; 16] = [
    ParamSpec::choice(
        6,
        "TYPE",
        ValFmt::Names(&ReverbType::NAMES),
        5.0,
        0.0,
        Change::Crossfade,
    )
    .ident("TYPE")
    .glyph(FocusGlyph::None),
    ParamSpec::continuous(
        1,
        "TIME",
        ValFmt::Uni,
        0.0,
        1.0,
        0.5,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("TIME")
    .glyph(REV),
    ParamSpec::continuous(
        2,
        "DAMP",
        ValFmt::Uni,
        0.0,
        1.0,
        0.3,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("DAMP")
    .glyph(REV),
    // GATE's LENGTH moves 2 % a tick; QUAD's panel ticks a table step.
    ParamSpec::continuous(
        3,
        "SIZE",
        ValFmt::Uni,
        0.0,
        1.0,
        0.5,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("SIZE")
    .glyph(REV),
    ParamSpec::continuous(
        4,
        "MIX",
        ValFmt::Law(Law::Pct),
        0.0,
        1.0,
        1.0,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("MIX")
    .glyph(REV),
    ParamSpec::continuous(
        7,
        "TONE",
        ValFmt::Uni,
        0.0,
        1.0,
        0.3,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("TONE")
    .glyph(REV),
    ParamSpec::continuous(
        8,
        "DIFFUSE",
        ValFmt::Uni,
        0.0,
        1.0,
        0.4,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("DIFFUSE")
    .short("DIFF")
    .glyph(REV),
    ParamSpec::continuous(
        9,
        "PRE-DLY",
        ValFmt::Uni,
        0.0,
        1.0,
        0.0,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("PREDELAY")
    .short("PRE")
    .glyph(REV),
    ParamSpec::continuous(
        10,
        "SHAPE",
        ValFmt::Uni,
        0.0,
        1.0,
        0.2,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("SHAPE")
    .glyph(REV),
    ParamSpec::continuous(
        11,
        "SMEAR",
        ValFmt::Uni,
        0.0,
        1.0,
        0.0,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("SMEAR")
    .glyph(REV),
    ParamSpec::continuous(
        12,
        "RATE",
        ValFmt::Uni,
        0.0,
        1.0,
        RATE_DEFAULT,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("RATE")
    .glyph(REV),
    ParamSpec::choice(
        13,
        "SYNC",
        ValFmt::Names(&RevSync::NAMES),
        2.0,
        0.0,
        Change::Snap,
    )
    .ident("SYNC")
    .glyph(FocusGlyph::None),
    ParamSpec::continuous(
        14,
        "DENSITY",
        ValFmt::Uni,
        0.0,
        1.0,
        DENSITY_DEFAULT,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("DENSITY")
    .short("DENS")
    .glyph(REV),
    // REV › DUCK (ADR 0295): AMOUNT and RELEASE on its page.
    ParamSpec::continuous(
        15,
        "DUCK",
        ValFmt::Law(Law::Pct),
        0.0,
        1.0,
        0.0,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("DUCK"),
    ParamSpec::continuous(
        16,
        "RELEASE",
        ValFmt::Law(Law::GlideTime),
        0.0,
        1.0,
        DUCK_RELEASE_DEFAULT,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("DUCK_RELEASE"),
    // The return's SMART EQ role (ADR 0296): BACK unless moved.
    ParamSpec::choice(
        17,
        "REV ROLE",
        ValFmt::Names(&crate::part_eq::smart::ROLE_NAMES),
        2.0,
        WASH_ROLE.code() as f32,
        Change::Snap,
    )
    .ident("ROLE")
    .glyph(FocusGlyph::None),
];

impl Block for ReverbParams {
    fn specs(&self) -> &'static [ParamSpec] {
        &REVERB_SPECS
    }

    // Out of line: the trait's defaults each call them.
    #[inline(never)]
    fn get(&self, id: ParamId) -> f32 {
        match id {
            Self::TYPE => self.kind.index() as f32,
            Self::TIME => self.time,
            Self::DAMPING => self.damping,
            Self::SIZE => self.size,
            Self::MIX => self.mix,
            Self::TONE => self.tone,
            Self::DIFFUSE => self.diffuse,
            Self::PREDELAY => self.predelay,
            Self::SHAPE => self.shape,
            Self::SMEAR => self.smear,
            Self::RATE => self.rate,
            Self::SYNC => self.sync as u8 as f32,
            Self::DENSITY => self.density,
            Self::DUCK => self.duck,
            Self::DUCK_RELEASE => self.duck_release,
            Self::ROLE => f32::from(self.role.code()),
            _ => 0.0,
        }
    }

    /// TYPE stores only the TYPE: a load or a CC keeps the stored knobs
    /// (`with_type` is the UI's).
    #[inline(never)]
    fn write(&mut self, id: ParamId, v: f32) {
        match id {
            Self::TYPE => self.kind = ReverbType::at(v),
            Self::TIME => self.time = v,
            Self::DAMPING => self.damping = v,
            Self::SIZE => self.size = v,
            Self::MIX => self.mix = v,
            Self::TONE => self.tone = v,
            Self::DIFFUSE => self.diffuse = v,
            Self::PREDELAY => self.predelay = v,
            Self::SHAPE => self.shape = v,
            Self::SMEAR => self.smear = v,
            Self::RATE => self.rate = v,
            Self::SYNC => self.sync = RevSync::at(v),
            Self::DENSITY => self.density = v,
            Self::DUCK => self.duck = v,
            Self::DUCK_RELEASE => self.duck_release = v,
            Self::ROLE => self.role = Role::from_f32(v),
            _ => {}
        }
    }

    /// The default's body, out of line: `nudge` and `snap` would each
    /// inline it, and the twelve-way `write` with it.
    #[inline(never)]
    fn set(&mut self, id: ParamId, v: f32) {
        if let Some(s) = self.spec(id) {
            self.write(id, s.quantized(v));
        }
    }

    fn enum_code(&self, id: ParamId) -> Option<u8> {
        match id {
            Self::TYPE => Some(self.kind.disk_code()),
            Self::SYNC => Some(self.sync.disk_code()),
            Self::ROLE => Some(self.role.code()),
            _ => None,
        }
    }

    fn enum_ident(&self, id: ParamId) -> Option<&'static str> {
        match id {
            Self::TYPE => Some(self.kind.disk_ident()),
            Self::SYNC => Some(self.sync.disk_ident()),
            Self::ROLE => Some(self.role.ident()),
            _ => None,
        }
    }

    fn set_enum_code(&mut self, id: ParamId, code: u8) -> bool {
        match id {
            Self::TYPE => apply_code(ReverbType::from_disk_code(code), |t| self.kind = t),
            Self::SYNC => apply_code(RevSync::from_disk_code(code), |s| self.sync = s),
            Self::ROLE => apply_code(Role::from_code(code), |r| self.role = r),
            _ => false,
        }
    }
}
