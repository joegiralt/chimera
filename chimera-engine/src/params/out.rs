// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::block::{Block, ParamId, ParamSpec, Smoothing, ValFmt};
use crate::dsp::SendLevel;

/// Voice output stage: level into the mixer and pan.
#[derive(Clone, Copy, Debug)]
pub struct OutParams {
    pub volume: f32,
    /// OUT PAN (ADR 0294): each note's place, a knob and a destination.
    pub pan: crate::stereo::VoicePan,
    /// AMP's BASE (ADR 0292): where the VCA destination's sum of routes
    /// starts, 0..1; 0, every Sound's before it, is today's VCA. Read only
    /// with a route into VCA.
    pub vca: f32,
    /// AMP's VEL: the VCA's velocity sensitivity, 0..1.
    pub vca_vel: f32,
    /// Chorus, delay, reverb sends (`FxBus` order): the Sound's own, eased
    /// by the mixer (ADR 0123) as their tapered gain (ADR 0278).
    pub sends: [SendLevel; crate::dsp::fx_bus::FX_SENDS],
    /// The VCA's low-pass gate (ADR 0195), `[LPG, DECAY, STRIKE]`, 0..1
    /// each, all 0 a plain VCA: LPG couples darkening to gain, DECAY is the
    /// vactrol's fall, STRIKE pings it at each note-on.
    pub gate: [f32; 3],
    /// AMP › STEREO's WIDTH (ADR 0294): the Part's side, eased by its
    /// stage (`stereo::kern::widths`), read from the Sound as the sends are.
    pub width: crate::stereo::Width,
}

/// INIT's OUT LEVEL: ALGO INIT's C4 at velocity 100 at the factory median,
/// −22 LUFS on P1 (ADR 0063); 45/128, on the knob's grid.
pub const INIT_VOLUME: f32 = 45.0 / 128.0;

impl Default for OutParams {
    fn default() -> Self {
        Self {
            volume: INIT_VOLUME,
            pan: crate::stereo::VoicePan::CENTRE,
            vca: 0.0,
            vca_vel: 1.0,
            sends: [SendLevel::OFF; crate::dsp::fx_bus::FX_SENDS],
            gate: [0.0; 3],
            width: crate::stereo::Width::UNITY,
        }
    }
}

impl OutParams {
    pub const VOLUME: ParamId = ParamId(0);
    pub const PAN: ParamId = ParamId(1);
    pub const VCA: ParamId = ParamId(2);
    pub const VCA_VEL: ParamId = ParamId(3);
    pub const SEND1: ParamId = ParamId(4);
    pub const SEND2: ParamId = ParamId(5);
    pub const SEND3: ParamId = ParamId(6);
    pub const SENDS: [ParamId; crate::dsp::fx_bus::FX_SENDS] =
        [Self::SEND1, Self::SEND2, Self::SEND3];
    pub const LPG: ParamId = ParamId(7);
    pub const DECAY: ParamId = ParamId(8);
    pub const STRIKE: ParamId = ParamId(9);
    /// AMP › STEREO (ADR 0294).
    pub const WIDTH: ParamId = ParamId(10);

    /// The gate runs (ADR 0195): LPG, DECAY or STRIKE above 0, as played.
    #[inline(always)]
    pub fn gated(&self) -> bool {
        self.gate.iter().any(|&k| k > 0.0)
    }
}

/// Volume and VEL are read by `Voice`'s VCA every block, VCA (AMP's
/// BASE, ADR 0292) too where a route into it exists; PAN places each note
/// of every engine but DRUM, a knob and a destination (ADR 0294). LPG,
/// DECAY and STRIKE are the VCA's gate (ADR 0195). WIDTH is the Part's
/// side's, read at the Part's stage (ADR 0294).
pub static OUT_SPECS: [ParamSpec; 11] = [
    ParamSpec::continuous(
        0,
        "LEVEL",
        ValFmt::Uni,
        0.0,
        1.0,
        INIT_VOLUME,
        1.0 / 128.0,
        true,
        Smoothing::STAGE,
    )
    .ident("LEVEL")
    .glyph(crate::glyph::FocusGlyph::LevelBar),
    ParamSpec::continuous(
        1,
        "PAN",
        ValFmt::Pan,
        -1.0,
        1.0,
        0.0,
        2.0 / 128.0,
        true,
        Smoothing::KNOB,
    )
    .ident("PAN"),
    // The VCA destination; AMP's cell names it BASE (ADR 0292).
    ParamSpec::continuous(
        2,
        "VCA",
        ValFmt::Uni,
        0.0,
        1.0,
        0.0,
        1.0 / 128.0,
        true,
        Smoothing::KNOB,
    )
    .ident("VCA"),
    ParamSpec::continuous(
        3,
        "VEL",
        ValFmt::Uni,
        0.0,
        1.0,
        1.0,
        1.0 / 128.0,
        false,
        Smoothing::KNOB,
    )
    .ident("VEL"),
    ParamSpec::continuous(
        4,
        "CHORUS",
        ValFmt::Uni,
        0.0,
        1.0,
        0.0,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("SEND1")
    .glyph(crate::glyph::FocusGlyph::LevelBar),
    ParamSpec::continuous(
        5,
        "DELAY",
        ValFmt::Uni,
        0.0,
        1.0,
        0.0,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("SEND2")
    .glyph(crate::glyph::FocusGlyph::LevelBar),
    ParamSpec::continuous(
        6,
        "REVERB",
        ValFmt::Uni,
        0.0,
        1.0,
        0.0,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("SEND3")
    .glyph(crate::glyph::FocusGlyph::LevelBar),
    ParamSpec::continuous(
        7,
        "LPG",
        ValFmt::Uni,
        0.0,
        1.0,
        0.0,
        1.0 / 128.0,
        true,
        Smoothing::KNOB,
    )
    .ident("LPG"),
    ParamSpec::continuous(
        8,
        "DECAY",
        ValFmt::Uni,
        0.0,
        1.0,
        0.0,
        1.0 / 128.0,
        true,
        Smoothing::KNOB,
    )
    .ident("DECAY")
    .short("DCAY"),
    ParamSpec::continuous(
        9,
        "STRIKE",
        ValFmt::Uni,
        0.0,
        1.0,
        0.0,
        1.0 / 128.0,
        true,
        Smoothing::KNOB,
    )
    .ident("STRIKE")
    .short("STRK"),
    // 0 mono, 64 (unity) as panned, 127 twice the side (ADR 0294).
    ParamSpec::continuous(
        10,
        "WIDTH",
        ValFmt::Uni,
        0.0,
        2.0,
        1.0,
        2.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .ident("WIDTH"),
];

impl Block for OutParams {
    fn specs(&self) -> &'static [ParamSpec] {
        &OUT_SPECS
    }

    #[inline(never)]
    fn get(&self, id: ParamId) -> f32 {
        match id {
            Self::VOLUME => self.volume,
            Self::PAN => self.pan.get(),
            Self::VCA => self.vca,
            Self::VCA_VEL => self.vca_vel,
            // The sends, then the gate (ADR 0195): ids 4–6 and 7–9.
            ParamId(i @ 4..=6) => self.sends[usize::from(i - 4)].get(),
            ParamId(i @ 7..=9) => self.gate[usize::from(i - 7)],
            Self::WIDTH => self.width.get(),
            _ => 0.0,
        }
    }

    #[inline(never)]
    fn write(&mut self, id: ParamId, v: f32) {
        match id {
            Self::VOLUME => self.volume = v,
            Self::PAN => self.pan = crate::stereo::VoicePan::new(v),
            Self::VCA => self.vca = v,
            Self::VCA_VEL => self.vca_vel = v,
            ParamId(i @ 4..=6) => self.sends[usize::from(i - 4)] = SendLevel::new(v),
            ParamId(i @ 7..=9) => self.gate[usize::from(i - 7)] = v,
            Self::WIDTH => self.width = crate::stereo::Width::new(v),
            _ => {}
        }
    }
}
