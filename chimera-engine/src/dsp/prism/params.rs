// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM's stored settings: four layered tones, each a TONE block (what it
//! plays, its filter and amp) and a TMOD block (its pitch and filter
//! envelopes and two LFOs), stored as bytes as ALGO stores its operators
//! and read as `ToneSettings` (`settings`). One copy lives in the shared
//! engine settings (ADR 0413).

use super::convert::{trunc_i16, trunc_u32};
use super::env::EnvSettings;
use super::lfo::{LfoSettings, LfoShape};
use super::period::{KEYS, RING, RING_HIGH, VOWEL_AH, VOWEL_OO};
use super::strike::{CHIFF, GLASS, TINE, WOOD};
use super::svf::FilterMode;
use super::tone::{ToneSettings, WaveSource};
use crate::addr::Tone;
use crate::block::{Block, OFF_ON, ParamId, ParamSpec};
use crate::dsp::algo::math::clampf;
use crate::dsp::algo::waves::WaveId;
use crate::params::ParamSnapshot;

mod specs;

pub use specs::{PRISM_MOD_SPECS, PRISM_TONE_SPECS};

const WAVE_COUNT: usize = 26;

/// The WAVE list, in code order: ALGO's 16 tables, the loop recipes, the
/// strikes and NOISE. Append only: a code is frozen once shipped.
pub static PRISM_WAVES: [WaveSource; WAVE_COUNT] = [
    WaveSource::Table(WaveId::W1),
    WaveSource::Table(WaveId::W2),
    WaveSource::Table(WaveId::W3),
    WaveSource::Table(WaveId::W4),
    WaveSource::Table(WaveId::W5),
    WaveSource::Table(WaveId::W6),
    WaveSource::Table(WaveId::W7),
    WaveSource::Table(WaveId::W8),
    WaveSource::Table(WaveId::TRI),
    WaveSource::Table(WaveId::SAW),
    WaveSource::Table(WaveId::SQR),
    WaveSource::Table(WaveId::P25),
    WaveSource::Table(WaveId::P12),
    WaveSource::Table(WaveId::TSAW),
    WaveSource::Table(WaveId::RSQR),
    WaveSource::Table(WaveId::SSAW),
    WaveSource::Loop(&RING),
    WaveSource::Loop(&KEYS),
    WaveSource::Loop(&RING_HIGH),
    WaveSource::Loop(&VOWEL_AH),
    WaveSource::Loop(&VOWEL_OO),
    WaveSource::Strike(&GLASS),
    WaveSource::Strike(&TINE),
    WaveSource::Strike(&CHIFF),
    WaveSource::Strike(&WOOD),
    WaveSource::Noise,
];

/// Each WAVE's frozen ident, also its name on the page, beside
/// `PRISM_WAVES`.
pub static WAVE_IDENTS: [&str; WAVE_COUNT] = [
    "W1", "W2", "W3", "W4", "W5", "W6", "W7", "W8", "TRI", "SAW", "SQR", "P25", "P12", "TSAW",
    "RSQR", "SSAW", "RING", "KEYS", "RINGHI", "AH", "OO", "GLASS", "TINE", "CHIFF", "WOOD",
    "NOISE",
];

/// A tone's WAVE: a place in `PRISM_WAVES`, so never out of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wave(u8);

impl Wave {
    pub const SAW: Wave = Wave(9);
    /// The highest code.
    const LAST: u8 = 25;
    /// The loop recipes' codes, RING to OO.
    const LOOPS: core::ops::RangeInclusive<u8> = 16..=20;

    pub fn from_code(code: u8) -> Option<Wave> {
        (usize::from(code) < WAVE_COUNT).then_some(Wave(code))
    }

    pub const fn code(self) -> u8 {
        self.0
    }

    /// A loop recipe, built at its note's start (`budget::LOOP_BUILD`): a
    /// code compare, for the onsets' check.
    #[inline(always)]
    pub fn is_loop(self) -> bool {
        Self::LOOPS.contains(&self.0)
    }

    /// A strike: a one-shot that hands its tone back.
    pub fn is_strike(self) -> bool {
        matches!(self.source(), WaveSource::Strike(_))
    }

    pub fn source(self) -> WaveSource {
        PRISM_WAVES
            .get(usize::from(self.0))
            .copied()
            .unwrap_or(WaveSource::Noise)
    }

    pub fn ident(self) -> &'static str {
        name_at(&WAVE_IDENTS, self.0)
    }
}

/// F.MODE's values, in code order.
const FILTER_MODES: [FilterMode; 4] = [
    FilterMode::Off,
    FilterMode::Lp,
    FilterMode::Bp,
    FilterMode::Hp,
];
static FILTER_MODE_NAMES: [&str; 4] = ["OFF", "LP", "BP", "HP"];

const fn filter_code(mode: FilterMode) -> u8 {
    match mode {
        FilterMode::Off => 0,
        FilterMode::Lp => 1,
        FilterMode::Bp => 2,
        FilterMode::Hp => 3,
    }
}

fn filter_of(code: u8) -> Option<FilterMode> {
    FILTER_MODES.get(usize::from(code)).copied()
}

/// An LFO's SHAPE values, in code order.
const LFO_SHAPES: [LfoShape; 5] = [
    LfoShape::Tri,
    LfoShape::Saw,
    LfoShape::Sqr,
    LfoShape::SampleHold,
    LfoShape::Random,
];
static LFO_SHAPE_NAMES: [&str; 5] = ["TRI", "SAW", "SQR", "S&H", "RND"];
static LFO_SHAPE_IDENTS: [&str; 5] = ["TRI", "SAW", "SQR", "SH", "RND"];

const fn shape_code(shape: LfoShape) -> u8 {
    match shape {
        LfoShape::Tri => 0,
        LfoShape::Saw => 1,
        LfoShape::Sqr => 2,
        LfoShape::SampleHold => 3,
        LfoShape::Random => 4,
    }
}

fn shape_of(code: u8) -> Option<LfoShape> {
    LFO_SHAPES.get(usize::from(code)).copied()
}

fn name_at(names: &'static [&'static str], code: u8) -> &'static str {
    names.get(usize::from(code)).copied().unwrap_or("")
}

/// `value` rounded and held to `0..=max`.
#[inline(never)]
fn to_u8(value: f32, max: u8) -> u8 {
    let held = clampf(libm::roundf(value), 0.0, f32::from(max));
    u8::try_from(trunc_u32(held)).unwrap_or(max)
}

/// `value` rounded and held to `lo..=hi`.
#[inline(never)]
fn to_i8(value: f32, lo: i8, hi: i8) -> i8 {
    let held = clampf(libm::roundf(value), f32::from(lo), f32::from(hi));
    i8::try_from(trunc_i16(held)).unwrap_or(0)
}

/// `code` as an Enum's value, if the list has it.
fn apply_code<T>(value: Option<T>, set: impl FnOnce(T)) -> bool {
    value.map(set).is_some()
}

/// A time byte in seconds: 0 none, then 1 ms doubling every 8 steps (about
/// 9 % a step), to 60 s at 127.
pub fn time_s(byte: u8) -> f32 {
    if byte == 0 {
        0.0
    } else {
        0.001 * libm::exp2f(f32::from(byte) / 8.0)
    }
}

/// An LFO RATE byte in Hz: 0.05 Hz doubling every 14 steps, to 27 Hz.
pub fn rate_hz(byte: u8) -> f32 {
    0.05 * libm::exp2f(f32::from(byte) / 14.0)
}

/// A pitch depth byte in cents, squared for fine vibrato near 0: ±1200
/// (an octave) at ±100.
pub fn depth_cents(byte: i8) -> f32 {
    let depth = f32::from(byte);
    depth * libm::fabsf(depth) * 0.12
}

/// A level byte as gain: squared, so the quiet end has room.
fn gain(byte: u8) -> f32 {
    let place = f32::from(byte) / 127.0;
    place * place
}

/// A filter depth byte in octaves: a twentieth of an octave a step.
fn octaves(byte: i8) -> f32 {
    f32::from(byte) / 20.0
}

fn percent(byte: u8) -> f32 {
    f32::from(byte) / 100.0
}

fn signed_percent(byte: i8) -> f32 {
    f32::from(byte) / 100.0
}

/// An attack, decay, sustain and release, each a byte (`time_s`; sustain
/// over 127).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Adsr {
    pub attack: u8,
    pub decay: u8,
    pub sustain: u8,
    pub release: u8,
}

impl Adsr {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_prism.params.adsr"))]
    fn settings(self) -> EnvSettings {
        EnvSettings::adsr(
            time_s(self.attack),
            time_s(self.decay),
            f32::from(self.sustain) / 127.0,
            time_s(self.release),
        )
    }
}

/// One tone's TONE block: what it plays, its key range, pitch, filter and
/// amp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToneParams {
    /// Hz, as the Sound filter's CUTOFF: a float, so a sweep never steps.
    pub cutoff: f32,
    pub on: bool,
    pub wave: Wave,
    pub low: u8,
    pub high: u8,
    /// 0..=127, squared to gain.
    pub level: u8,
    /// −64 left … 63 right.
    pub pan: i8,
    /// Semitones, ±48.
    pub coarse: i8,
    /// Cents, ±50.
    pub fine: i8,
    /// Percent of the keyboard's pitch, 0..=200.
    pub key_follow: u8,
    /// Cents of random detune a note, 0..=100.
    pub random: u8,
    pub filter: FilterMode,
    /// Percent, 0..=100.
    pub reso: u8,
    /// Percent of an octave of cutoff per octave of key, ±100.
    pub filter_key: i8,
    /// Velocity to cutoff, twentieths of an octave, ±120.
    pub filter_vel: i8,
    /// The filter envelope's depth, twentieths of an octave, ±120.
    pub filter_env: i8,
    pub amp: Adsr,
    /// Percent of level that follows velocity.
    pub amp_vel: u8,
    /// dB per octave of key around middle C, ±12.
    pub key_bias: i8,
}

impl ToneParams {
    /// A SAW at full level over the keyboard, unfiltered, released over
    /// 0.3 s; off.
    pub const DEFAULT: Self = Self {
        cutoff: 20_000.0,
        on: false,
        wave: Wave::SAW,
        low: 0,
        high: 127,
        level: 127,
        pan: 0,
        coarse: 0,
        fine: 0,
        key_follow: 100,
        random: 0,
        filter: FilterMode::Off,
        reso: 0,
        filter_key: 0,
        filter_vel: 0,
        filter_env: 0,
        amp: Adsr {
            attack: 0,
            decay: 0,
            sustain: 127,
            release: 66,
        },
        amp_vel: 50,
        key_bias: 0,
    };

    pub const ON: ParamId = ParamId(0);
    pub const WAVE: ParamId = ParamId(1);
    pub const LOW: ParamId = ParamId(2);
    pub const HIGH: ParamId = ParamId(3);
    pub const LEVEL: ParamId = ParamId(4);
    pub const PAN: ParamId = ParamId(5);
    pub const COARSE: ParamId = ParamId(6);
    pub const FINE: ParamId = ParamId(7);
    pub const KEYF: ParamId = ParamId(8);
    pub const RAND: ParamId = ParamId(9);
    pub const F_MODE: ParamId = ParamId(10);
    pub const CUTOFF: ParamId = ParamId(11);
    pub const RESO: ParamId = ParamId(12);
    pub const F_KEYF: ParamId = ParamId(13);
    pub const F_VEL: ParamId = ParamId(14);
    pub const F_ENV: ParamId = ParamId(15);
    pub const A_ATK: ParamId = ParamId(16);
    pub const A_DEC: ParamId = ParamId(17);
    pub const A_SUS: ParamId = ParamId(18);
    pub const A_REL: ParamId = ParamId(19);
    pub const A_VEL: ParamId = ParamId(20);
    pub const A_KEYB: ParamId = ParamId(21);

    /// This tone as it plays, with its envelopes and LFOs from `mods`.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_prism.params.tone"))]
    pub fn settings(&self, mods: &ModParams) -> ToneSettings {
        ToneSettings {
            on: self.on,
            wave: self.wave.source(),
            low: self.low,
            high: self.high,
            level: gain(self.level),
            pan: clampf(f32::from(self.pan) / 64.0, -1.0, 1.0),
            coarse_st: f32::from(self.coarse),
            fine_cents: f32::from(self.fine),
            key_follow: percent(self.key_follow),
            random_cents: f32::from(self.random),
            pitch_env: mods.pitch_env(),
            pitch_env_cents: depth_cents(mods.pitch_depth),
            filter: self.filter,
            cutoff_hz: self.cutoff,
            reso: percent(self.reso),
            filter_key_follow: signed_percent(self.filter_key),
            vel_to_cutoff_oct: octaves(self.filter_vel),
            filter_env: mods.filter_env.settings(),
            filter_env_oct: octaves(self.filter_env),
            amp_env: self.amp.settings(),
            vel_to_amp: percent(self.amp_vel),
            key_bias_db: f32::from(self.key_bias),
            lfos: [mods.lfos[0].settings(), mods.lfos[1].settings()],
        }
    }
}

impl Block for ToneParams {
    fn specs(&self) -> &'static [ParamSpec] {
        &PRISM_TONE_SPECS
    }

    fn get(&self, id: ParamId) -> f32 {
        match id {
            Self::ON => f32::from(u8::from(self.on)),
            Self::WAVE => f32::from(self.wave.code()),
            Self::LOW => f32::from(self.low),
            Self::HIGH => f32::from(self.high),
            Self::LEVEL => f32::from(self.level),
            Self::PAN => f32::from(self.pan),
            Self::COARSE => f32::from(self.coarse),
            Self::FINE => f32::from(self.fine),
            Self::KEYF => f32::from(self.key_follow),
            Self::RAND => f32::from(self.random),
            Self::F_MODE => f32::from(filter_code(self.filter)),
            Self::CUTOFF => self.cutoff,
            Self::RESO => f32::from(self.reso),
            Self::F_KEYF => f32::from(self.filter_key),
            Self::F_VEL => f32::from(self.filter_vel),
            Self::F_ENV => f32::from(self.filter_env),
            Self::A_ATK => f32::from(self.amp.attack),
            Self::A_DEC => f32::from(self.amp.decay),
            Self::A_SUS => f32::from(self.amp.sustain),
            Self::A_REL => f32::from(self.amp.release),
            Self::A_VEL => f32::from(self.amp_vel),
            Self::A_KEYB => f32::from(self.key_bias),
            _ => 0.0,
        }
    }

    fn write(&mut self, id: ParamId, v: f32) {
        match id {
            Self::ON => self.on = to_u8(v, 1) == 1,
            Self::WAVE => self.wave = Wave(to_u8(v, Wave::LAST)),
            Self::LOW => self.low = to_u8(v, 127),
            Self::HIGH => self.high = to_u8(v, 127),
            Self::LEVEL => self.level = to_u8(v, 127),
            Self::PAN => self.pan = to_i8(v, -64, 63),
            Self::COARSE => self.coarse = to_i8(v, -48, 48),
            Self::FINE => self.fine = to_i8(v, -50, 50),
            Self::KEYF => self.key_follow = to_u8(v, 200),
            Self::RAND => self.random = to_u8(v, 100),
            Self::F_MODE => self.filter = filter_of(to_u8(v, 3)).unwrap_or(FilterMode::Off),
            Self::CUTOFF => self.cutoff = v,
            Self::RESO => self.reso = to_u8(v, 100),
            Self::F_KEYF => self.filter_key = to_i8(v, -100, 100),
            Self::F_VEL => self.filter_vel = to_i8(v, -120, 120),
            Self::F_ENV => self.filter_env = to_i8(v, -120, 120),
            Self::A_ATK => self.amp.attack = to_u8(v, 127),
            Self::A_DEC => self.amp.decay = to_u8(v, 127),
            Self::A_SUS => self.amp.sustain = to_u8(v, 127),
            Self::A_REL => self.amp.release = to_u8(v, 127),
            Self::A_VEL => self.amp_vel = to_u8(v, 100),
            Self::A_KEYB => self.key_bias = to_i8(v, -12, 12),
            _ => {}
        }
    }

    fn enum_code(&self, id: ParamId) -> Option<u8> {
        match id {
            Self::ON => Some(u8::from(self.on)),
            Self::WAVE => Some(self.wave.code()),
            Self::F_MODE => Some(filter_code(self.filter)),
            _ => None,
        }
    }

    fn enum_ident(&self, id: ParamId) -> Option<&'static str> {
        match id {
            Self::ON => Some(name_at(&OFF_ON, u8::from(self.on))),
            Self::WAVE => Some(self.wave.ident()),
            Self::F_MODE => Some(name_at(&FILTER_MODE_NAMES, filter_code(self.filter))),
            _ => None,
        }
    }

    fn set_enum_code(&mut self, id: ParamId, code: u8) -> bool {
        match id {
            Self::ON => apply_code((code <= 1).then_some(code == 1), |on| self.on = on),
            Self::WAVE => apply_code(Wave::from_code(code), |wave| self.wave = wave),
            Self::F_MODE => apply_code(filter_of(code), |mode| self.filter = mode),
            _ => false,
        }
    }
}

/// One of a tone's two LFOs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToneLfo {
    pub shape: LfoShape,
    /// `rate_hz`.
    pub rate: u8,
    /// `time_s`.
    pub delay: u8,
    /// `time_s`.
    pub fade: u8,
    pub key_trigger: bool,
    /// `depth_cents`.
    pub pitch: i8,
    /// Twentieths of an octave of cutoff.
    pub filter: i8,
    /// Percent of level.
    pub amp: i8,
}

impl ToneLfo {
    /// A 5 Hz triangle that moves nothing.
    pub const DEFAULT: Self = Self {
        shape: LfoShape::Tri,
        rate: 93,
        delay: 0,
        fade: 0,
        key_trigger: true,
        pitch: 0,
        filter: 0,
        amp: 0,
    };

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_prism.params.lfo"))]
    fn settings(&self) -> LfoSettings {
        LfoSettings {
            shape: self.shape,
            rate_hz: rate_hz(self.rate),
            delay_s: time_s(self.delay),
            fade_s: time_s(self.fade),
            key_trigger: self.key_trigger,
            to_pitch_cents: depth_cents(self.pitch),
            to_cutoff_oct: octaves(self.filter),
            to_amp: signed_percent(self.amp),
        }
    }

    fn get(&self, field: LfoField) -> f32 {
        match field {
            LfoField::Shape => f32::from(shape_code(self.shape)),
            LfoField::Rate => f32::from(self.rate),
            LfoField::Delay => f32::from(self.delay),
            LfoField::Fade => f32::from(self.fade),
            LfoField::KeyTrigger => f32::from(u8::from(self.key_trigger)),
            LfoField::Pitch => f32::from(self.pitch),
            LfoField::Filter => f32::from(self.filter),
            LfoField::Amp => f32::from(self.amp),
        }
    }

    fn write(&mut self, field: LfoField, value: f32) {
        match field {
            LfoField::Shape => self.shape = shape_of(to_u8(value, 4)).unwrap_or(LfoShape::Tri),
            LfoField::Rate => self.rate = to_u8(value, 127),
            LfoField::Delay => self.delay = to_u8(value, 127),
            LfoField::Fade => self.fade = to_u8(value, 127),
            LfoField::KeyTrigger => self.key_trigger = to_u8(value, 1) == 1,
            LfoField::Pitch => self.pitch = to_i8(value, -100, 100),
            LfoField::Filter => self.filter = to_i8(value, -120, 120),
            LfoField::Amp => self.amp = to_i8(value, -100, 100),
        }
    }
}

/// An LFO's param, its place after the LFO's first id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LfoField {
    Shape,
    Rate,
    Delay,
    Fade,
    KeyTrigger,
    Pitch,
    Filter,
    Amp,
}

impl LfoField {
    const ALL: [LfoField; 8] = [
        LfoField::Shape,
        LfoField::Rate,
        LfoField::Delay,
        LfoField::Fade,
        LfoField::KeyTrigger,
        LfoField::Pitch,
        LfoField::Filter,
        LfoField::Amp,
    ];
}

/// One tone's TMOD block: its pitch envelope (a start, a middle and back to
/// 0, JD-800 style), its filter envelope's times and two LFOs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModParams {
    /// Percent of the depth, ±100.
    pub pitch_start: i8,
    pub pitch_t1: u8,
    pub pitch_mid: i8,
    pub pitch_t2: u8,
    /// The release, to 0.
    pub pitch_t3: u8,
    /// `depth_cents`.
    pub pitch_depth: i8,
    pub filter_env: Adsr,
    pub lfos: [ToneLfo; 2],
}

impl ModParams {
    /// No pitch envelope; a filter envelope that falls over half a second
    /// (heard once F.ENV has depth); two still LFOs.
    pub const DEFAULT: Self = Self {
        pitch_start: 0,
        pitch_t1: 0,
        pitch_mid: 0,
        pitch_t2: 0,
        pitch_t3: 0,
        pitch_depth: 0,
        filter_env: Adsr {
            attack: 0,
            decay: 72,
            sustain: 0,
            release: 66,
        },
        lfos: [ToneLfo::DEFAULT; 2],
    };

    pub const P_START: ParamId = ParamId(0);
    pub const P_T1: ParamId = ParamId(1);
    pub const P_MID: ParamId = ParamId(2);
    pub const P_T2: ParamId = ParamId(3);
    pub const P_T3: ParamId = ParamId(4);
    pub const P_DEPTH: ParamId = ParamId(5);
    pub const F_ATK: ParamId = ParamId(6);
    pub const F_DEC: ParamId = ParamId(7);
    pub const F_SUS: ParamId = ParamId(8);
    pub const F_REL: ParamId = ParamId(9);
    /// LFO 1's first id: SHAPE, then RATE, DELAY, FADE, KEYTRIG, PITCH,
    /// FILTER and AMP. LFO 2's follow.
    pub const L1_SHAPE: ParamId = ParamId(10);
    pub const L1_RATE: ParamId = ParamId(11);
    pub const L1_DELAY: ParamId = ParamId(12);
    pub const L1_FADE: ParamId = ParamId(13);
    pub const L1_KEYTRIG: ParamId = ParamId(14);
    pub const L1_PITCH: ParamId = ParamId(15);
    pub const L1_FILTER: ParamId = ParamId(16);
    pub const L1_AMP: ParamId = ParamId(17);
    pub const L2_SHAPE: ParamId = ParamId(18);
    pub const L2_RATE: ParamId = ParamId(19);
    pub const L2_DELAY: ParamId = ParamId(20);
    pub const L2_FADE: ParamId = ParamId(21);
    pub const L2_KEYTRIG: ParamId = ParamId(22);
    pub const L2_PITCH: ParamId = ParamId(23);
    pub const L2_FILTER: ParamId = ParamId(24);
    pub const L2_AMP: ParamId = ParamId(25);

    /// The pitch envelope: start → middle over T1, → 0 over T2, held at 0,
    /// released over T3.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_prism.params.pitch_env")
    )]
    fn pitch_env(&self) -> EnvSettings {
        EnvSettings {
            times_s: [
                time_s(self.pitch_t1),
                time_s(self.pitch_t2),
                0.0,
                time_s(self.pitch_t3),
            ],
            levels: [
                signed_percent(self.pitch_mid),
                0.0,
                0.0,
                signed_percent(self.pitch_start),
            ],
        }
    }

    /// The LFO `id` is a param of and which, if it is one.
    fn lfo(&mut self, id: ParamId) -> Option<(&mut ToneLfo, LfoField)> {
        let [first, second] = &mut self.lfos;
        let (lfo, at) = match id.0.checked_sub(Self::L1_SHAPE.0)? {
            at @ 0..8 => (first, at),
            at @ 8..16 => (second, at - 8),
            _ => return None,
        };
        Some((lfo, *LfoField::ALL.get(usize::from(at))?))
    }

    fn lfo_ref(&self, id: ParamId) -> Option<(&ToneLfo, LfoField)> {
        let [first, second] = &self.lfos;
        let (lfo, at) = match id.0.checked_sub(Self::L1_SHAPE.0)? {
            at @ 0..8 => (first, at),
            at @ 8..16 => (second, at - 8),
            _ => return None,
        };
        Some((lfo, *LfoField::ALL.get(usize::from(at))?))
    }
}

impl Block for ModParams {
    fn specs(&self) -> &'static [ParamSpec] {
        &PRISM_MOD_SPECS
    }

    fn get(&self, id: ParamId) -> f32 {
        match id {
            Self::P_START => f32::from(self.pitch_start),
            Self::P_T1 => f32::from(self.pitch_t1),
            Self::P_MID => f32::from(self.pitch_mid),
            Self::P_T2 => f32::from(self.pitch_t2),
            Self::P_T3 => f32::from(self.pitch_t3),
            Self::P_DEPTH => f32::from(self.pitch_depth),
            Self::F_ATK => f32::from(self.filter_env.attack),
            Self::F_DEC => f32::from(self.filter_env.decay),
            Self::F_SUS => f32::from(self.filter_env.sustain),
            Self::F_REL => f32::from(self.filter_env.release),
            _ => self.lfo_ref(id).map_or(0.0, |(lfo, field)| lfo.get(field)),
        }
    }

    fn write(&mut self, id: ParamId, v: f32) {
        match id {
            Self::P_START => self.pitch_start = to_i8(v, -100, 100),
            Self::P_T1 => self.pitch_t1 = to_u8(v, 127),
            Self::P_MID => self.pitch_mid = to_i8(v, -100, 100),
            Self::P_T2 => self.pitch_t2 = to_u8(v, 127),
            Self::P_T3 => self.pitch_t3 = to_u8(v, 127),
            Self::P_DEPTH => self.pitch_depth = to_i8(v, -100, 100),
            Self::F_ATK => self.filter_env.attack = to_u8(v, 127),
            Self::F_DEC => self.filter_env.decay = to_u8(v, 127),
            Self::F_SUS => self.filter_env.sustain = to_u8(v, 127),
            Self::F_REL => self.filter_env.release = to_u8(v, 127),
            _ => {
                if let Some((lfo, field)) = self.lfo(id) {
                    lfo.write(field, v);
                }
            }
        }
    }

    fn enum_code(&self, id: ParamId) -> Option<u8> {
        let (lfo, field) = self.lfo_ref(id)?;
        match field {
            LfoField::Shape => Some(shape_code(lfo.shape)),
            LfoField::KeyTrigger => Some(u8::from(lfo.key_trigger)),
            LfoField::Rate
            | LfoField::Delay
            | LfoField::Fade
            | LfoField::Pitch
            | LfoField::Filter
            | LfoField::Amp => None,
        }
    }

    fn enum_ident(&self, id: ParamId) -> Option<&'static str> {
        let (lfo, field) = self.lfo_ref(id)?;
        match field {
            LfoField::Shape => Some(name_at(&LFO_SHAPE_IDENTS, shape_code(lfo.shape))),
            LfoField::KeyTrigger => Some(name_at(&OFF_ON, u8::from(lfo.key_trigger))),
            LfoField::Rate
            | LfoField::Delay
            | LfoField::Fade
            | LfoField::Pitch
            | LfoField::Filter
            | LfoField::Amp => None,
        }
    }

    fn set_enum_code(&mut self, id: ParamId, code: u8) -> bool {
        let Some((lfo, field)) = self.lfo(id) else {
            return false;
        };
        match field {
            LfoField::Shape => apply_code(shape_of(code), |shape| lfo.shape = shape),
            LfoField::KeyTrigger => {
                apply_code((code <= 1).then_some(code == 1), |on| lfo.key_trigger = on)
            }
            LfoField::Rate
            | LfoField::Delay
            | LfoField::Fade
            | LfoField::Pitch
            | LfoField::Filter
            | LfoField::Amp => false,
        }
    }
}

/// PRISM's settings: four tones' TONE and TMOD blocks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrismParams {
    pub tones: [ToneParams; 4],
    pub mods: [ModParams; 4],
}

impl PrismParams {
    /// Tone A a SAW, the others off: a neutral PRISM Sound plays.
    pub const DEFAULT: Self = Self {
        tones: [
            ToneParams {
                on: true,
                ..ToneParams::DEFAULT
            },
            ToneParams::DEFAULT,
            ToneParams::DEFAULT,
            ToneParams::DEFAULT,
        ],
        mods: [ModParams::DEFAULT; 4],
    };

    pub fn tone(&self, tone: Tone) -> &ToneParams {
        let [a_tone, b_tone, c_tone, d_tone] = &self.tones;
        match tone {
            Tone::A => a_tone,
            Tone::B => b_tone,
            Tone::C => c_tone,
            Tone::D => d_tone,
        }
    }

    pub fn tone_mut(&mut self, tone: Tone) -> &mut ToneParams {
        let [a_tone, b_tone, c_tone, d_tone] = &mut self.tones;
        match tone {
            Tone::A => a_tone,
            Tone::B => b_tone,
            Tone::C => c_tone,
            Tone::D => d_tone,
        }
    }

    pub fn mods(&self, tone: Tone) -> &ModParams {
        let [a_mods, b_mods, c_mods, d_mods] = &self.mods;
        match tone {
            Tone::A => a_mods,
            Tone::B => b_mods,
            Tone::C => c_mods,
            Tone::D => d_mods,
        }
    }

    pub fn mods_mut(&mut self, tone: Tone) -> &mut ModParams {
        let [a_mods, b_mods, c_mods, d_mods] = &mut self.mods;
        match tone {
            Tone::A => a_mods,
            Tone::B => b_mods,
            Tone::C => c_mods,
            Tone::D => d_mods,
        }
    }
}

impl Default for PrismParams {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Tone `tone` of `params`' Sound as it plays; another engine's Sound
/// reads PRISM's neutral (ADR 0413). Bank 2's: only the tones read it.
#[inline(never)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_prism.params.settings")
)]
pub fn settings(params: &ParamSnapshot, tone: Tone) -> ToneSettings {
    let prism = params.prism();
    prism.tone(tone).settings(prism.mods(tone))
}
