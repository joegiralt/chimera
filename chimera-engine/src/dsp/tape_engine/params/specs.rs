// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::oneshot::SliceCode;
use super::choices::{Choice, Direction, Drift, KeyMode, Retrig, StretchType, Tron, Wow};
use super::{
    DIRECTION_NAMES, MODEL_NAMES, MachineIndex, SLICE_NAMES, STRETCH_DEFAULTS, TapeEngineParams,
    TapeMachine, TapeModel,
};
use crate::block::{
    Block, Change, DiskCode, Motion, ParamId, ParamSpec, Smoothing, ValFmt, apply_code,
    identity_code,
};
use crate::dsp::algo::math::exp2;
use crate::dsp::modulator::law::Law;

/// DRAG in seconds: 10 to 500 ms, exponential.
pub fn drag_s(drag: f32) -> f32 {
    use crate::dsp::modulator::law::DRAG_TIME;
    DRAG_TIME.min * exp2(DRAG_TIME.oct * drag)
}

const fn unit(
    id: u8,
    label: &'static str,
    default: f32,
    modulatable: bool,
    smoothing: Smoothing,
) -> ParamSpec {
    ParamSpec::continuous(
        id,
        label,
        ValFmt::Uni,
        0.0,
        1.0,
        default,
        1.0 / 128.0,
        modulatable,
        smoothing,
    )
}

/// Every machine cell shows the machine's glyph (ADR 0173).
const TAPE: crate::glyph::FocusGlyph = crate::glyph::FocusGlyph::Tape;

/// The five macros are modulatable (read every block, eased), and START,
/// latched by ONE's and TRON's first block; DRAG is live; the rest is read
/// at note-on or at a wrap. ROOT and PERIOD have no cell: a pick
/// copies them from the source.
pub static TAPE_ENGINE_SPECS: [ParamSpec; 24] = [
    // The neutral is WALK in DIRECTION LOOP.
    ParamSpec::choice(
        0,
        "MODEL",
        ValFmt::Names(&MODEL_NAMES),
        3.0,
        0.0,
        Change::Crossfade,
    )
    .ident("MODEL")
    .glyph(TAPE),
    // A matrix destination, latched at note-on: VEL → START (private #698).
    unit(1, "START", 0.0, true, Smoothing::NoteOn).ident("START"),
    unit(2, "END", 1.0, false, Smoothing::NoteOn).ident("END"),
    unit(3, "POSITION", 0.0, true, Smoothing::KNOB)
        .short("POS")
        .ident("POSITION")
        .glyph(TAPE),
    ParamSpec::continuous(
        4,
        "MOTION",
        ValFmt::Bi,
        -1.0,
        1.0,
        0.0,
        1.0 / 64.0,
        true,
        Smoothing::KNOB,
    )
    .short("MOT")
    .ident("MOTION")
    .glyph(TAPE),
    unit(5, "TAPE", 0.0, true, Smoothing::KNOB)
        .ident("TAPE")
        .glyph(TAPE),
    unit(6, "AGE", 0.0, true, Smoothing::KNOB)
        .ident("AGE")
        .glyph(TAPE),
    unit(7, "SIZE", 1.0, true, Smoothing::KNOB)
        .ident("SIZE")
        .glyph(TAPE),
    ParamSpec::continuous(
        8,
        "XFADE",
        ValFmt::Uni,
        0.0,
        0.5,
        0.1,
        1.0 / 256.0,
        false,
        Smoothing::NoteOn,
    )
    .short("XFD")
    .ident("XFADE")
    .glyph(TAPE),
    // A time: it bends the release (FADE) or the finger's pull.
    unit(9, "DRAG", 0.3, false, Smoothing::Own)
        .ident("DRAG")
        .glyph(TAPE),
    ParamSpec::choice(
        10,
        "TYPE",
        ValFmt::Names(&["CLASSIC", "CLS POLY", "GRAIN"]),
        2.0,
        0.0,
        Change::NoteOn,
    )
    .ident("TYPE")
    .glyph(TAPE),
    ParamSpec::continuous(
        11,
        "ROOT",
        ValFmt::Uni,
        0.0,
        12_700.0,
        6_000.0,
        1.0,
        false,
        Smoothing::NoteOn,
    )
    .ident("ROOT"),
    ParamSpec::continuous(
        12,
        "PERIOD",
        ValFmt::Uni,
        0.0,
        65_536.0,
        0.0,
        1.0,
        false,
        Smoothing::NoteOn,
    )
    .ident("PERIOD"),
    ParamSpec::choice(
        13,
        "SLICE",
        ValFmt::Names(&SLICE_NAMES),
        17.0,
        0.0,
        Change::NoteOn,
    )
    .short("SLC")
    .ident("SLICE")
    .glyph(crate::glyph::FocusGlyph::None),
    ParamSpec::choice(
        14,
        "WOW",
        ValFmt::Names(&["CAPSTAN", "WARBLE"]),
        1.0,
        0.0,
        Change::NoteOn,
    )
    .ident("WOW")
    .glyph(TAPE),
    // WALK's DIRECTION, MODE on disk (ADR 0203): LOOP by default.
    ParamSpec::choice(
        15,
        "DIRECTION",
        ValFmt::Names(&DIRECTION_NAMES),
        3.0,
        2.0,
        Change::NoteOn,
    )
    .short("DIR")
    .ident("MODE")
    .glyph(TAPE),
    ParamSpec::choice(
        16,
        "RETRIG",
        ValFmt::Names(&["STACK", "CUT"]),
        1.0,
        0.0,
        Change::NoteOn,
    )
    .short("RTG")
    .ident("RETRIG")
    .glyph(crate::glyph::FocusGlyph::None),
    ParamSpec::choice(
        19,
        "TRON",
        ValFmt::Names(&["OFF", "ON"]),
        1.0,
        0.0,
        Change::NoteOn,
    )
    .ident("TRON")
    .glyph(crate::glyph::FocusGlyph::Switch),
    // Read at note-on: each note steps POSITION by up to DRIFT (ADR 0203).
    unit(20, "DRIFT", 0.0, false, Smoothing::NoteOn)
        .short("DFT")
        .ident("DRIFT")
        .glyph(TAPE),
    ParamSpec::choice(
        21,
        "KEY",
        ValFmt::Names(&["POSITION", "PITCH"]),
        1.0,
        0.0,
        Change::NoteOn,
    )
    .ident("KEY")
    .glyph(TAPE),
    // STRETCH's (ADR 0204): read every block, so a turn moves the grains
    // to come; the playing ones finish where they started. Not
    // modulatable: no route reaches them (as XFADE and DRAG).
    ParamSpec::continuous(
        22,
        "LENGTH",
        ValFmt::Law(Law::StretchLength),
        0.0,
        1.0,
        STRETCH_DEFAULTS.length,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .short("LEN")
    .ident("STRETCH_LENGTH")
    .glyph(TAPE),
    ParamSpec::continuous(
        23,
        "GRAIN",
        ValFmt::Law(Law::GrainSize),
        0.0,
        1.0,
        STRETCH_DEFAULTS.grain,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .short("GRN")
    .ident("GRAIN")
    .glyph(TAPE),
    ParamSpec::continuous(
        24,
        "SPRAY",
        ValFmt::Law(Law::Pct),
        0.0,
        1.0,
        STRETCH_DEFAULTS.spray,
        1.0 / 128.0,
        false,
        Smoothing::Own,
    )
    .short("SPR")
    .ident("SPRAY")
    .glyph(TAPE),
    // FINISH: the cell's END, a word apart from the window's END.
    ParamSpec::stepped(
        25,
        "FINISH",
        ValFmt::Names(&["HOLD", "STOP"]),
        0.0,
        1.0,
        STRETCH_DEFAULTS.finish,
        false,
        Motion::Stepped(Change::Snap),
    )
    .ident("STRETCH_END")
    .glyph(TAPE),
];

impl Block for TapeEngineParams {
    fn specs(&self) -> &'static [ParamSpec] {
        &TAPE_ENGINE_SPECS
    }

    #[inline(never)]
    fn get(&self, id: ParamId) -> f32 {
        match id {
            Self::MODEL => self.machine.value(),
            Self::START => self.start,
            Self::END => self.end,
            Self::POSITION => self.position,
            Self::MOTION => self.motion,
            Self::TAPE => self.tape,
            Self::AGE => self.age,
            Self::SIZE => self.size,
            Self::XFADE => self.xfade,
            Self::DRAG => self.drag,
            Self::TYPE => self.kind.value(),
            Self::ROOT => self.root,
            Self::PERIOD => self.period,
            Self::SLICE => self.slice.code() as f32,
            Self::WOW => self.wow.value(),
            Self::MODE => self.direction.value(),
            Self::RETRIG => self.retrig.value(),
            Self::TRON => self.tron.value(),
            Self::DRIFT => self.drift.get(),
            Self::KEY => self.key.value(),
            Self::LENGTH => self.stretch.length,
            Self::GRAIN => self.stretch.grain,
            Self::SPRAY => self.stretch.spray,
            Self::FINISH => self.stretch.finish,
            _ => 0.0,
        }
    }

    #[inline(never)]
    fn write(&mut self, id: ParamId, v: f32) {
        match id {
            Self::MODEL => self.set_machine(TapeMachine::from_index(MachineIndex(v as u8))),
            Self::START => self.start = v,
            Self::END => self.end = v,
            Self::POSITION => self.position = v,
            Self::MOTION => self.motion = v,
            Self::TAPE => self.tape = v,
            Self::AGE => self.age = v,
            Self::SIZE => self.size = v,
            Self::XFADE => self.xfade = v,
            Self::DRAG => self.drag = v,
            Self::TYPE => set(&mut self.kind, v),
            Self::ROOT => self.root = v,
            Self::PERIOD => self.period = v,
            Self::SLICE => self.slice = SliceCode::new(v as u8),
            Self::WOW => set(&mut self.wow, v),
            Self::MODE => set(&mut self.direction, v),
            Self::RETRIG => set(&mut self.retrig, v),
            Self::TRON => set(&mut self.tron, v),
            Self::DRIFT => self.drift = Drift::of(v),
            Self::KEY => set(&mut self.key, v),
            Self::LENGTH => self.stretch.length = v,
            Self::GRAIN => self.stretch.grain = v,
            Self::SPRAY => self.stretch.spray = v,
            Self::FINISH => self.stretch.finish = v,
            _ => {}
        }
    }

    fn enum_code(&self, id: ParamId) -> Option<u8> {
        match id {
            Self::MODEL => Some(self.model().disk_code()),
            Self::TYPE => Some(self.kind.disk_code()),
            Self::SLICE => Some(self.slice.code()),
            Self::WOW => Some(self.wow.disk_code()),
            Self::MODE => Some(self.direction.disk_code()),
            Self::RETRIG => Some(self.retrig.disk_code()),
            Self::TRON => Some(self.tron.disk_code()),
            Self::KEY => Some(self.key.disk_code()),
            _ => None,
        }
    }

    fn enum_ident(&self, id: ParamId) -> Option<&'static str> {
        match id {
            Self::MODEL => Some(self.model().disk_ident()),
            Self::TYPE => Some(self.kind.disk_ident()),
            Self::SLICE => Some(SLICE_IDENTS[usize::from(self.slice.code())]),
            Self::WOW => Some(self.wow.disk_ident()),
            Self::MODE => Some(self.direction.disk_ident()),
            Self::RETRIG => Some(self.retrig.disk_ident()),
            Self::TRON => Some(self.tron.disk_ident()),
            Self::KEY => Some(self.key.disk_ident()),
            _ => None,
        }
    }

    fn set_enum_code(&mut self, id: ParamId, code: u8) -> bool {
        match id {
            Self::MODEL => apply_code(TapeModel::from_disk_code(code), |m| {
                self.set_machine(TapeMachine::of(m))
            }),
            Self::TYPE => apply_code(StretchType::from_disk_code(code), |k| self.kind = k),
            // SLICE is on hold (`slice_in_play`): a file's, any MODEL's,
            // loads as OFF.
            Self::SLICE => apply_code(identity_code(&TAPE_ENGINE_SPECS, id, code), |_| {
                self.slice = SliceCode::OFF
            }),
            Self::WOW => apply_code(Wow::from_disk_code(code), |w| self.wow = w),
            Self::MODE => apply_code(Direction::from_disk_code(code), |d| self.direction = d),
            Self::RETRIG => apply_code(Retrig::from_disk_code(code), |r| self.retrig = r),
            Self::TRON => apply_code(Tron::from_disk_code(code), |t| self.tron = t),
            Self::KEY => apply_code(KeyMode::from_disk_code(code), |k| self.key = k),
            _ => false,
        }
    }
}

/// `v` into `x` when it names a variant.
fn set<T: Choice>(x: &mut T, v: f32) {
    if let Some(c) = T::from_value(v) {
        *x = c;
    }
}

/// SLICE's frozen idents, by code.
const SLICE_IDENTS: [&str; 18] = [
    "OFF", "NOTE", "S1", "S2", "S3", "S4", "S5", "S6", "S7", "S8", "S9", "S10", "S11", "S12",
    "S13", "S14", "S15", "S16",
];
