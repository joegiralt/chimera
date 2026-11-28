// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::FilterParams;
use crate::block::{Block, Change, DiskCode, ParamId, ParamSpec, Smoothing, ValFmt, apply_code};
use crate::dsp::filter::k2040::VOICE_LABELS;
use crate::dsp::filter::{FilterKind, FilterMode, K2040Voice, KIND_NAMES};
use crate::dsp::modulator::pick;
use crate::taps::{FM3_IN_NAMES, Jack, JackPair, QM_IN_NAMES};

impl Default for FilterParams {
    fn default() -> Self {
        Self {
            cutoff: 1000.0,
            resonance: 0.0,
            level: 0.5,
            kind: FilterKind::Svf,
            mode: FilterKind::Svf.default_mode(),
            voice: K2040Voice::Rev2,
            stability: 1.0,
            fb: 0.0,
            morph: 0.0,
            jacks: JackPair::DEFAULT,
        }
    }
}

impl FilterParams {
    pub const CUTOFF: ParamId = ParamId(0);
    pub const RESONANCE: ParamId = ParamId(1);
    // 2 (DRIVE), 3 (FM), 4 (ENV) and 5 (KEY) are retired, never reused
    // (ADR 0009); DRIVE translates to LEVEL on load (ADR 0096).
    pub const KIND: ParamId = ParamId(6);
    pub const MODE: ParamId = ParamId(7);
    pub const FM3_IN: ParamId = ParamId(8);
    // 9 and 10 stay unused: the routing spec left them for never-built params.
    pub const QM_IN: ParamId = ParamId(11);
    pub const LEVEL: ParamId = ParamId(12);
    pub const VOICE: ParamId = ParamId(13);
    pub const STAB: ParamId = ParamId(14);
    pub const FB: ParamId = ParamId(15);
    pub const MORPH: ParamId = ParamId(16);

    pub fn mode(&self) -> FilterMode {
        self.mode
    }

    pub fn kind(&self) -> FilterKind {
        self.kind
    }

    /// Change KIND (spec § 7): MODE stays if the new kind has it.
    pub fn set_kind(&mut self, k: FilterKind) {
        *self = crate::dsp::filter::kind_change(*self, k);
    }

    /// `kind_change` and the filter's crossfade call this; each sets MODE.
    pub(crate) fn set_kind_raw(&mut self, k: FilterKind) {
        self.kind = k;
    }

    /// The filter's steady bill over LP24 (`FilterKind::cost`).
    pub const fn filter_cost(&self) -> crate::hw::Cost {
        self.kind.cost(self.voice)
    }

    /// FM3 IN, as stored (`Jack::effective` says what it acts as).
    pub fn fm3_src(&self) -> Jack {
        self.jacks.fm3()
    }

    /// QM IN, as stored.
    pub fn qm_src(&self) -> Jack {
        self.jacks.qm()
    }

    /// Sets FM3 IN if `j` is one of its choices; returns whether it did.
    /// Only the jack: `filter_panel::repatch` also moves the route.
    pub fn set_fm3_src(&mut self, j: Jack) -> bool {
        self.jacks.with_fm3(j).map(|p| self.jacks = p).is_some()
    }

    /// Sets QM IN if `j` is one of its choices; returns whether it did.
    pub fn set_qm_src(&mut self, j: Jack) -> bool {
        self.jacks.with_qm(j).map(|p| self.jacks = p).is_some()
    }

    /// Sets `m` if the kind has it; returns whether it did.
    pub fn set_mode(&mut self, m: FilterMode) -> bool {
        let ok = self.kind.modes().contains(&m);
        if ok {
            self.mode = m;
        }
        ok
    }
}

/// Every one read by `Voice` per block; MODE is an Enum, so not modulatable.
pub static FILTER_SPECS: [ParamSpec; 11] = [
    // 1/24 octave a tick, shown in Hz (ADR 0107).
    ParamSpec::continuous(
        0,
        "CUTOFF",
        ValFmt::Law(crate::dsp::modulator::law::Law::Cutoff),
        crate::dsp::modulator::law::CUTOFF_HZ.min,
        20000.0,
        1000.0,
        0.0,
        true,
        Smoothing::KNOB,
    )
    .ticks_per_octave(24.0)
    .ident("CUTOFF")
    .octaves(crate::dsp::filter::CUTOFF_OCTAVES)
    .short("CUT"),
    ParamSpec::continuous(
        1,
        "RESO",
        ValFmt::Uni,
        0.0,
        1.0,
        0.0,
        1.0 / 128.0,
        true,
        Smoothing::KNOB,
    )
    .ident("RESO"),
    // INPUT LEVEL (ADR 0155): the cell and column say INPUT.
    ParamSpec::continuous(
        12,
        "INPUT LEVEL",
        ValFmt::Uni,
        0.0,
        1.0,
        0.5,
        1.0 / 128.0,
        true,
        Smoothing::STAGE,
    )
    .ident("LEVEL")
    .short("INPUT"),
    // TYPE on screen; its ident stays KIND.
    ParamSpec::choice(
        6,
        "TYPE",
        ValFmt::Names(&KIND_NAMES),
        (KIND_NAMES.len() - 1) as f32,
        0.0,
        Change::Crossfade,
    )
    .ident("KIND")
    .glyph(crate::glyph::FocusGlyph::None),
    // CLEAN's labels and LP4's index: the FLT view shows the kind's own
    // (`FilterKind::mode_labels`), and defaults go through `default_mode`.
    ParamSpec::choice(
        7,
        "MODE",
        ValFmt::Names(FilterKind::Svf.mode_labels()),
        7.0,
        2.0,
        Change::Crossfade,
    )
    .ident("MODE")
    .glyph(crate::glyph::FocusGlyph::None),
    // The 2040's VOICE (spec § 3): REV2 or EXPNDR, two peers.
    ParamSpec::choice(
        13,
        "VOICE",
        ValFmt::Names(&VOICE_LABELS),
        1.0,
        0.0,
        Change::Crossfade,
    )
    .ident("VOICE")
    .glyph(crate::glyph::FocusGlyph::None),
    // STABILITY (ADR 0168): VA's STAB, the same law, on the chip.
    ParamSpec::continuous(
        14,
        "STAB",
        ValFmt::Uni,
        0.0,
        1.0,
        1.0,
        1.0 / 128.0,
        true,
        Smoothing::KNOB,
    )
    .ident("STAB")
    .glyph(crate::glyph::FocusGlyph::Stability),
    // FB (ADR 0190): bipolar, the filter's output a sample late into FREQ.
    ParamSpec::continuous(
        15,
        "FEEDBACK",
        ValFmt::Bi,
        -1.0,
        1.0,
        0.0,
        2.0 / 128.0,
        true,
        Smoothing::KNOB,
    )
    .ident("FB")
    .short("FDBK")
    .glyph(crate::glyph::FocusGlyph::Feedback),
    // SEM's MODE (ADR 0192): LP through the notch to HP, a knob that
    // glides and a matrix destination; its cell says MODE.
    ParamSpec::continuous(
        16,
        "SEM MODE",
        ValFmt::Uni,
        0.0,
        1.0,
        0.0,
        1.0 / 128.0,
        true,
        Smoothing::KNOB,
    )
    .ident("MORPH")
    .short("MODE"),
    // The jacks (spec § 2): patching, not sound. Indexes into their choices.
    ParamSpec::choice(
        8,
        "FREQ SRC",
        ValFmt::Names(&FM3_IN_NAMES),
        7.0,
        0.0,
        Change::Snap,
    )
    .ident("FM3IN")
    .patching()
    .glyph(crate::glyph::FocusGlyph::None),
    ParamSpec::choice(
        11,
        "RES SRC",
        ValFmt::Names(&QM_IN_NAMES),
        9.0,
        3.0,
        Change::Snap,
    )
    .ident("QMIN")
    .patching()
    .glyph(crate::glyph::FocusGlyph::None),
];

/// MODE as `kind` has it: its own names, its last index and its default,
/// so a DIRTY index 3 reads NOTCH1, not CLEAN's fourth of eight.
const fn mode_spec(kind: FilterKind) -> ParamSpec {
    let (modes, default) = (kind.modes(), kind.default_mode() as u8);
    let mut d = 0;
    while modes[d] as u8 != default {
        d += 1;
    }
    ParamSpec::choice(
        7,
        "MODE",
        ValFmt::Names(kind.mode_labels()),
        (modes.len() - 1) as f32,
        d as f32,
        Change::Crossfade,
    )
    .ident("MODE")
    .glyph(crate::glyph::FocusGlyph::None)
}

/// `mode_spec` for each of `FilterKind::BUILT`.
static MODE_SPECS: [ParamSpec; FilterKind::BUILT.len()] = [
    mode_spec(FilterKind::BUILT[0]),
    mode_spec(FilterKind::BUILT[1]),
    mode_spec(FilterKind::BUILT[2]),
    mode_spec(FilterKind::BUILT[3]),
    mode_spec(FilterKind::BUILT[4]),
];

impl Block for FilterParams {
    fn specs(&self) -> &'static [ParamSpec] {
        &FILTER_SPECS
    }

    /// MODE's range and names are the kind's (`mode_spec`).
    fn spec(&self, id: ParamId) -> Option<&'static ParamSpec> {
        if id == Self::MODE {
            let k = FilterKind::BUILT.iter().position(|&k| k == self.kind)?;
            return Some(&MODE_SPECS[k]);
        }
        crate::block::find_spec(self.specs(), id)
    }

    #[inline(never)]
    fn get(&self, id: ParamId) -> f32 {
        match id {
            Self::CUTOFF => self.cutoff,
            Self::RESONANCE => self.resonance,
            Self::LEVEL => self.level,
            Self::KIND => FilterKind::BUILT
                .iter()
                .position(|&k| k == self.kind)
                .unwrap_or(0) as f32,
            Self::MODE => self
                .kind
                .modes()
                .iter()
                .position(|&m| m == self.mode)
                .unwrap_or(0) as f32,
            Self::VOICE => self.voice as u8 as f32,
            Self::STAB => self.stability,
            Self::FB => self.fb,
            Self::MORPH => self.morph,
            Self::FM3_IN => self.jacks.fm3_index() as f32,
            Self::QM_IN => self.jacks.qm_index() as f32,
            _ => 0.0,
        }
    }

    #[inline(never)]
    fn write(&mut self, id: ParamId, v: f32) {
        match id {
            Self::CUTOFF => self.cutoff = v,
            Self::RESONANCE => self.resonance = v,
            Self::LEVEL => self.level = v,
            Self::KIND => self.set_kind(FilterKind::from_index(v)),
            Self::MODE => {
                let m = self.kind.modes();
                self.set_mode(m[(v.max(0.0) as usize).min(m.len() - 1)]);
            }
            Self::VOICE => self.voice = K2040Voice::from_index(v),
            Self::STAB => self.stability = v,
            Self::FB => self.fb = v,
            Self::MORPH => self.morph = v,
            Self::FM3_IN => {
                self.set_fm3_src(pick(&Jack::FM3_CHOICES, v));
            }
            Self::QM_IN => {
                self.set_qm_src(pick(&Jack::QM_CHOICES, v));
            }
            _ => {}
        }
    }

    fn enum_code(&self, id: ParamId) -> Option<u8> {
        match id {
            Self::KIND => Some(self.kind.disk_code()),
            Self::MODE => Some(self.mode.disk_code()),
            Self::VOICE => Some(self.voice.disk_code()),
            Self::FM3_IN => Some(self.fm3_src().disk_code()),
            Self::QM_IN => Some(self.qm_src().disk_code()),
            _ => None,
        }
    }

    fn enum_ident(&self, id: ParamId) -> Option<&'static str> {
        match id {
            Self::KIND => Some(self.kind.disk_ident()),
            Self::MODE => Some(self.mode.disk_ident()),
            Self::VOICE => Some(self.voice.disk_ident()),
            Self::FM3_IN => Some(self.fm3_src().disk_ident()),
            Self::QM_IN => Some(self.qm_src().disk_ident()),
            _ => None,
        }
    }

    /// MODE's code is the mode's own, and it is refused if the KIND lacks it.
    fn set_enum_code(&mut self, id: ParamId, code: u8) -> bool {
        match id {
            Self::KIND => apply_code(FilterKind::from_disk_code(code), |k| self.set_kind(k)),
            Self::MODE => FilterMode::from_disk_code(code).is_some_and(|m| self.set_mode(m)),
            Self::VOICE => apply_code(K2040Voice::from_disk_code(code), |v| self.voice = v),
            // Refused unless one of the jack's choices (FM3 IN never ENV 1).
            Self::FM3_IN => Jack::from_disk_code(code).is_some_and(|j| self.set_fm3_src(j)),
            Self::QM_IN => Jack::from_disk_code(code).is_some_and(|j| self.set_qm_src(j)),
            _ => false,
        }
    }
}
