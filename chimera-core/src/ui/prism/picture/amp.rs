// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! AMP's picture (the glyph design's `G['AMP']`): each tone's envelope
//! on the dB axis, C4 at velocity 100, with its handles, the lit stage
//! and A D S R under it, as `viz::envelope` draws an envelope; dotted, the
//! soft hit (A.VEL); dashed, the note an octave up (A.KEYB). In white,
//! dotted and tagged ALL, the layered note: every tone that plays C4,
//! summed as power.
//!
//! Also what HOME and F.ENV share with it: the envelopes in time, a
//! tone's gain, the handles, the stage words and the small marks.

use core::fmt::Write;

use embedded_graphics::pixelcolor::{Rgb565, RgbColor};

use super::common::{
    Column, DB_RANGE, DbAxis, DbTrace, Level, Look, Stroke, TagBox, TimeAxis, Zoom, chevron, db,
    db_ticks, fx, label_width, level_gain, looks, px, scale_bar, tone_tag,
};
use super::{PictureCtx, Plot, ToneLook};
use crate::dsp::clampf;
use crate::dsp::prism::params::{Adsr, ToneParams};
use crate::dsp::prism::tone::WaveSource;
use crate::ui::fmt::{FmtBuf, fixed};
use crate::ui::prism::ToneSel;
use crate::ui::prism::colour::ink;
use crate::ui::saver::note_name;
use crate::ui::tape_strip::Paint;
use crate::ui::theme;

// ---------------------------------------------------------------- words

/// The pictures' words end to end, bank 2's: as literals they would
/// land in bank 1's rodata (as `ui::prism::hints`' do not).
static TEXT: [u8; 43] = *b"ADSRSOFT  DB OCTDEPTH ALLTONESOFF1001K10KL+";

/// `len` bytes of `TEXT` from `from`.
const fn cut(from: usize, len: usize) -> &'static str {
    let (_, tail) = TEXT.split_at(from);
    let (bytes, _) = tail.split_at(len);
    match core::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => "",
    }
}

/// The stage words under an envelope.
static STAGE_WORDS: [&str; 4] = [cut(0, 1), cut(1, 1), cut(2, 1), cut(3, 1)];
static SOFT: &str = cut(4, 5);
pub static SPACE: &str = cut(8, 1);
static DB_UNIT: &str = cut(9, 3);
pub static OCT_UNIT: &str = cut(12, 4);
pub static DEPTH: &str = cut(16, 6);
pub static ALL: &str = cut(22, 3);
pub static TONES: &str = cut(25, 5);
pub static TONE: &str = cut(25, 4);
pub static OFF: &str = cut(30, 3);
/// The Hz axis's marks, on the tall band.
pub static HZ_WORDS: [&str; 3] = [cut(33, 3), cut(36, 2), cut(38, 3)];
pub static LEFT: &str = cut(41, 1);
pub static RIGHT: &str = cut(3, 1);
static PLUS: &str = cut(42, 1);

// ---------------------------------------------------------------- time

/// A time byte in seconds: `params::time_s`'s law (0 none, then 1 ms
/// doubling every 8 steps), here so the pictures don't call it: called
/// from bank 2 too, bank 1 would keep it out of line (268 B).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn seconds(byte: u8) -> f32 {
    if byte == 0 {
        0.0
    } else {
        0.001 * libm::exp2f(f32::from(byte) / 8.0)
    }
}

/// An envelope's stage times, s, and its sustain, 0–1: env.rs's straight
/// lines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stages {
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

impl Stages {
    /// `adsr`'s bytes in seconds (`seconds`) and its sustain over 127.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn of(adsr: Adsr) -> Stages {
        Stages {
            attack: seconds(adsr.attack),
            decay: seconds(adsr.decay),
            sustain: f32::from(adsr.sustain) / 127.0,
            release: seconds(adsr.release),
        }
    }

    /// Where a picture lets the key go: a quarter past attack and decay,
    /// at least 0.1 s.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn note_off(self) -> f32 {
        (1.25 * (self.attack + self.decay)).max(0.1)
    }

    /// The level `seconds` in, the key held.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn held(self, seconds: f32) -> f32 {
        if seconds < self.attack {
            seconds / self.attack
        } else if seconds < self.attack + self.decay {
            1.0 + (self.sustain - 1.0) * (seconds - self.attack) / self.decay
        } else {
            self.sustain
        }
    }

    /// The level `seconds` in, the key let go at `note_off`: the release
    /// falls from where it was then.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn level(self, note_off: f32, seconds: f32) -> f32 {
        if seconds < 0.0 {
            0.0
        } else if seconds <= note_off {
            self.held(seconds)
        } else if self.release <= 0.0 {
            0.0
        } else {
            (self.held(note_off) * (1.0 - (seconds - note_off) / self.release)).max(0.0)
        }
    }

    /// The handles' times: the start, the peak, the sustain's start, the
    /// note-off and the release's end.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn handles(self, note_off: f32) -> [f32; 5] {
        [
            0.0,
            self.attack,
            self.attack + self.decay,
            note_off,
            note_off + self.release,
        ]
    }
}

/// A strike's own fall, its partials' energy (strike.rs), to nothing
/// where it hands its tone back; 1 for a wave that is no strike.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn strike_fall(tone: &ToneParams, seconds: f32) -> f32 {
    let WaveSource::Strike(recipe) = tone.wave.source() else {
        return 1.0;
    };
    if seconds > recipe.len_s {
        return 0.0;
    }
    let (mut now, mut start) = (0.0_f32, 0.0_f32);
    for partial in recipe.partials {
        let level = partial.level * libm::expf(-seconds / partial.decay_s);
        now += level * level;
        start += partial.level * partial.level;
    }
    libm::sqrtf(now / start.max(1e-9))
}

/// Whether `tone` is a strike, and its length then.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn strike_len(tone: &ToneParams) -> Option<f32> {
    match tone.wave.source() {
        WaveSource::Strike(recipe) => Some(recipe.len_s),
        WaveSource::Table(_) | WaveSource::Loop(_) | WaveSource::Noise => None,
    }
}

/// A tone's amp envelope as a picture plays it: its stages, a strike's
/// own fall over them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmpEnv {
    stages: Stages,
    tone: ToneParams,
}

impl AmpEnv {
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn of(tone: &ToneParams) -> AmpEnv {
        AmpEnv {
            stages: Stages::of(tone.amp),
            tone: *tone,
        }
    }

    /// The envelope `seconds` in, let go at `note_off`.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn at(&self, note_off: f32, seconds: f32) -> f32 {
        self.stages.level(note_off, seconds) * strike_fall(&self.tone, seconds)
    }
}

/// Which envelope a picture plays: AMP's and HOME's the amp, F.ENV's the
/// filter's. One window for all three, so each call lies in one place:
/// a call made from two would be shared by a machine outline in bank 1
/// (ADR 0175).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Envelope {
    Amp,
    Filter,
}

impl Envelope {
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn stages(self, look: &ToneLook) -> Stages {
        Stages::of(match self {
            Envelope::Amp => look.tone.amp,
            Envelope::Filter => look.mods.filter_env,
        })
    }

    /// How long `look` needs, let go at `note_off`: the amp until it has
    /// died, a strike its own length and a little; the filter to its
    /// release's end, none for a strike (it has handed the tone back).
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn need(self, look: &ToneLook, note_off: f32) -> f32 {
        match (self, strike_len(&look.tone)) {
            (Envelope::Amp, Some(len)) => (len * 1.15).max(0.2),
            (Envelope::Amp, None) => note_off + self.stages(look).release,
            (Envelope::Filter, Some(_)) => note_off + 0.02,
            (Envelope::Filter, None) => note_off + self.stages(look).release.max(0.02),
        }
    }
}

/// The note-off and the window for `ctx`'s scaled tones (the picked one,
/// or every tone on ALL) on `envelope`; `zoom` keeps the window.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn window(ctx: &PictureCtx, zoom: &Zoom, envelope: Envelope) -> (f32, f32) {
    // `common::scale_tones`' choice, by hand: its iterator's instance
    // would be bank 1's.
    let scaled = |at: usize, look: &ToneLook| match ctx.sel {
        ToneSel::All => look.on,
        ToneSel::One(tone) => tone.index() == at,
    };
    let mut note_off = 0.1_f32;
    for (at, look) in ctx.tones.iter().enumerate() {
        if scaled(at, look) {
            note_off = note_off.max(envelope.stages(look).note_off());
        }
    }
    let mut needed = 0.1_f32;
    for (at, look) in ctx.tones.iter().enumerate() {
        if scaled(at, look) {
            needed = needed.max(envelope.need(look, note_off));
        }
    }
    (note_off, zoom.window(needed))
}

// ---------------------------------------------------------------- gain

/// `byte` over 127.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn share(byte: u8) -> f32 {
    f32::from(byte) / 127.0
}

/// `10^(dB / 20) = 2^(dB · log2(10) / 20)`.
const OCTAVES_PER_DB: f32 = 0.166_096_4;

/// Tone `tone`'s velocity gain at `velocity`: A.VEL's share follows it.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn vel_gain(tone: &ToneParams, velocity: u8) -> f32 {
    1.0 - f32::from(tone.amp_vel) / 100.0 * (1.0 - share(velocity))
}

/// Tone `tone`'s gain on `note` at `velocity` (tone.rs): `(LEVEL/127)²`,
/// A.VEL's share, A.KEYB's dB an octave about C4, and the two pan gains
/// summed to mono: PAN is a trim of up to −3 dB until stereo tone pan
/// (chimera#138).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn tone_gain(tone: &ToneParams, velocity: u8, note: u8) -> f32 {
    let bias_db = f32::from(tone.key_bias) * (f32::from(note) - 60.0) / 12.0;
    let place = clampf(f32::from(tone.pan) / 64.0, -1.0, 1.0) + 1.0;
    let angle = place * core::f32::consts::FRAC_PI_4;
    let trim = (libm::cosf(angle) + libm::sinf(angle)) * core::f32::consts::FRAC_1_SQRT_2;
    let bias = libm::exp2f(bias_db * OCTAVES_PER_DB);
    level_gain(tone.level) * vel_gain(tone, velocity) * bias * trim
}

/// Whether `note` plays tone `tone`: inside LOW to HIGH, either order.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn in_range(tone: &ToneParams, note: u8) -> bool {
    note >= tone.low.min(tone.high) && note <= tone.low.max(tone.high)
}

// ---------------------------------------------------------------- light

/// `color` at `alpha` of its light (0–1), rounded per channel: the
/// design's alphas between the five levels, added at `Level::Full`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn shade(color: Rgb565, alpha: f32) -> Rgb565 {
    Rgb565::new(
        channel(color.r(), alpha),
        channel(color.g(), alpha),
        channel(color.b(), alpha),
    )
}

/// One 565 channel at `alpha`. A fn, not a closure: a closure takes no
/// `link_section`, and the outliner shares its code with bank 1.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn channel(value: u8, alpha: f32) -> u8 {
    u8::try_from(px(f32::from(value) * alpha)).unwrap_or(0)
}

/// `level`'s share of the light.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn alpha(level: Level) -> f32 {
    f32::from(level.twentieths()) / 20.0
}

/// `color` (already shaded) added between rows `from` and `to`, both
/// ends left out: the design's `fillCols`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn fill(column: &mut Column, (from, to): (f32, f32), color: Rgb565) {
    let (low, high) = (px(from.min(to)), px(from.max(to)));
    if high - low >= 2_i32 {
        column.span((low + 1_i32, high - 1_i32), color, Level::Full);
    }
}

/// The last column a curve stands above its base, and its row there:
/// where its tone tag goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tail(pub Option<(i32, f32)>);

impl Tail {
    /// Column `x` at `y`, against `base`.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn see(&mut self, x: i32, y: Option<f32>, base: i32) {
        if let Some(y) = y.filter(|&y| y < fx(base) - 1.0) {
            self.0 = Some((x, y));
        }
    }
}

/// A dB curve's row and its stroke, a column at a time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DbLine {
    pub trace: DbTrace,
    pub stroke: Stroke,
}

impl DbLine {
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn new(stroke: Stroke) -> DbLine {
        DbLine {
            trace: DbTrace::default(),
            stroke,
        }
    }

    /// The row at `gain` on `axis`, stroked onto `column`.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn at(&mut self, column: &mut Column, axis: DbAxis, gain: f32) -> Option<f32> {
        let y = self.trace.at(axis, gain);
        self.stroke.at(column, y);
        y
    }
}

/// A dotted stroke of `color` at `alpha`, a pixel every `dot`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn dotted(color: Rgb565, alpha: f32, dot: u8) -> Stroke {
    Stroke::new(shade(color, alpha), Level::Full).dotted(dot)
}

/// The key let go: a faint line, every third row from `top` to `base`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn note_off_line(column: &mut Column, (top, base): (i32, i32)) {
    for y in (top..=base).step_by(3) {
        column.set(y, theme::FAINT);
    }
}

// ---------------------------------------------------------------- marks

/// A handle's size: the design's `disc` of radius 1 or 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    Small,
    Large,
}

/// `(x, y, width, height)` held inside `band`, onto `on`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn clipped(
    on: &mut dyn Paint,
    band: Plot,
    (x, y, width, height): (i32, i32, i32, i32),
    color: Rgb565,
) {
    let (left, top) = (x.max(band.left), y.max(band.top));
    let (right, bottom) = (
        (x + width).min(band.right()),
        (y + height).min(band.bottom()),
    );
    if right > left && bottom > top {
        on.rect(left, top, right - left, bottom - top, color);
    }
}

/// A dot at `(x, y)`, inside `band`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn disc(on: &mut dyn Paint, band: Plot, (x, y): (i32, i32), dot: Dot, color: Rgb565) {
    let (long, short) = match dot {
        Dot::Small => (1_i32, 0_i32),
        Dot::Large => (2_i32, 1_i32),
    };
    let (wide, thin) = (2_i32 * long + 1_i32, 2_i32 * short + 1_i32);
    clipped(on, band, (x - long, y - short, wide, thin), color);
    clipped(on, band, (x - short, y - long, thin, wide), color);
}

/// `text` in the label face on a cleared box, so it reads over light;
/// `centred` about `x`, else from it.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn boxed(on: &mut dyn Paint, text: &str, (x, y): (i32, i32), centred: bool, color: Rgb565) {
    let width = label_width(text);
    let left = if centred { x - width / 2_i32 } else { x };
    on.rect(left - 1_i32, y - 7_i32, width + 3_i32, 9, theme::BG);
    on.label(text, left, y, color);
}

/// The selection's own colour: the picked tone's ink (MID while it is
/// off), the accent on ALL.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn lit_color(ctx: &PictureCtx) -> Rgb565 {
    match ctx.sel {
        ToneSel::All => theme::ACCENT,
        ToneSel::One(tone) => match ctx.tones.get(tone.index()) {
            Some(look) if look.on => ink(tone),
            Some(_) | None => theme::MID,
        },
    }
}

/// The tone the selection edits: the picked one, A on ALL.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn edited(ctx: &PictureCtx) -> &ToneLook {
    let [first, ..] = &ctx.tones;
    ctx.sel
        .tone()
        .and_then(|tone| ctx.tones.get(tone.index()))
        .unwrap_or(first)
}

/// An envelope's handles on one tone's curve: their columns, the rows
/// the curve passes them at, and the lit stage drawn over it 2 px and
/// glowing (`viz::envelope`'s lit stage and dots).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handles {
    pub xs: [i32; 5],
    rows: [Option<i32>; 5],
    lit: Option<usize>,
    stroke: Stroke,
}

impl Handles {
    /// `look`'s handles at `times` on `axis`, stage `lit` lit.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn new(axis: TimeAxis, times: [f32; 5], lit: Option<usize>, look: &Look) -> Handles {
        let wide = Stroke::new(look.color, Level::Full).wide(2);
        Handles {
            xs: times.map(|seconds| px(axis.x(seconds).min(fx(axis.right)))),
            rows: [None; 5],
            lit: lit.filter(|&stage| stage < STAGE_WORDS.len()),
            stroke: if look.dark {
                wide
            } else {
                wide.glowing(Level::Glow)
            },
        }
    }

    /// The curve at `y` on column `x`.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn at(&mut self, column: &mut Column, x: i32, y: Option<f32>) {
        for (&at, row) in self.xs.iter().zip(&mut self.rows) {
            if at == x {
                *row = y.map(px);
            }
        }
        let span = self
            .lit
            .and_then(|stage| Some((*self.xs.get(stage)?, *self.xs.get(stage + 1)?)));
        let inside = span.is_some_and(|(from, to)| x >= from && x <= to);
        self.stroke.at(column, y.filter(|_| inside));
    }

    /// The dots in `band`: the lit stage's ends large in `color`, the
    /// rest small in INK2.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn draw(&self, on: &mut dyn Paint, band: Plot, color: Rgb565) {
        for (handle, (&x, row)) in self.xs.iter().zip(self.rows).enumerate() {
            let Some(y) = row else {
                continue;
            };
            let at_lit = self
                .lit
                .is_some_and(|stage| handle == stage || handle == stage + 1);
            let (dot, dot_ink) = if at_lit {
                (Dot::Large, color)
            } else {
                (Dot::Small, theme::INK2)
            };
            disc(on, band, (x, y), dot, dot_ink);
        }
    }
}

/// A D S R centred under their stages at `xs` on baseline `y`, each
/// pushed clear of the last and kept left of `limit`; stage `lit` in
/// `color`, the rest MID.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn stage_labels(
    on: &mut dyn Paint,
    band: Plot,
    (xs, lit): ([i32; 5], Option<usize>),
    (y, limit): (i32, i32),
    color: Rgb565,
) {
    let mut right = band.left - 3_i32;
    for (stage, (word, ends)) in STAGE_WORDS.iter().zip(xs.windows(2)).enumerate() {
        let (Some(&from), Some(&to)) = (ends.first(), ends.get(1)) else {
            continue;
        };
        let width = label_width(word);
        let centred = px(fx(from + to) / 2.0 - fx(width) / 2.0);
        let x = centred.max(right + 3_i32).max(band.left).min(limit - width);
        let word_ink = if lit == Some(stage) {
            color
        } else {
            theme::MID
        };
        on.label(word, x, y, word_ink);
        right = x + width;
    }
}

/// `value` to `places` (0–2) decimals, `+` before it when it rounds
/// above 0 (the design's `sgnF`), then `unit`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn signed(words: &mut FmtBuf, value: f32, places: u32, unit: &str) {
    let scale = match places {
        0 => 1.0_f32,
        1 => 10.0_f32,
        _ => 100.0_f32,
    };
    if libm::roundf(value * scale) > 0.0 {
        words.write_str(PLUS).ok();
    }
    fixed(words, value, places, unit);
}

// ---------------------------------------------------------------- AMP

/// AMP's cells, in knob order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cell {
    /// A.ATK, A.DEC, A.SUS or A.REL: that stage lit.
    Stage(usize),
    /// A.VEL: the soft hit.
    Soft,
    /// A.KEYB: the octave up.
    Octave,
}

impl Cell {
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn of(focus: usize) -> Cell {
        match focus {
            4 => Cell::Soft,
            5 => Cell::Octave,
            stage => Cell::Stage(stage),
        }
    }

    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn lit(self) -> Option<usize> {
        match self {
            Cell::Stage(stage) => Some(stage),
            Cell::Soft | Cell::Octave => None,
        }
    }
}

/// AMP's window, kept between frames for its hysteresis.
static ZOOM: Zoom = Zoom::new();

/// One tone on AMP, a column at a time.
struct Layer {
    look: Look,
    env: AmpEnv,
    /// Playing the note: in the sum.
    live: bool,
    /// Its gain at the note, velocity 100.
    gain: f32,
    main: DbLine,
    /// The soft hit and the octave up, each with its gain: the lit tones
    /// with handles only.
    soft: Option<(DbLine, f32)>,
    octave: Option<(DbLine, f32)>,
    handles: Option<Handles>,
    tail: Tail,
    edge: Option<f32>,
}

/// AMP's words for `cell` on `ctx`: the soft hit's dB, the octave's
/// A.KEYB; none on ALL.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn readout(ctx: &PictureCtx, cell: Cell) -> FmtBuf {
    let mut words = FmtBuf::new();
    let (tone, note) = (&edited(ctx).tone, ctx.reference);
    if ctx.sel == ToneSel::All {
        return words;
    }
    match cell {
        Cell::Soft => {
            words.write_str(SOFT).ok();
            let soft = vel_gain(tone, note.soft) / vel_gain(tone, note.velocity);
            signed(&mut words, db(soft), 1, DB_UNIT);
        }
        Cell::Octave => {
            note_name(&mut words, i32::from(note.note) + 12_i32);
            words.write_str(SPACE).ok();
            signed(&mut words, fx(i32::from(tone.key_bias)), 0, DB_UNIT);
        }
        Cell::Stage(_) => {}
    }
    words
}

/// The layered note `seconds` in, let go at `note_off`: every live
/// tone's light summed as power.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn total(layers: &[Option<Layer>; 4], note_off: f32, seconds: f32) -> f32 {
    let mut power = 0.0_f32;
    for layer in layers.iter().flatten().filter(|layer| layer.live) {
        let level = layer.gain * layer.env.at(note_off, seconds);
        power += level * level;
    }
    libm::sqrtf(power)
}

/// ALL's tag in white, its baseline `y` (held to `floor`) from `x`,
/// stacked clear of the tones' tags `placed`, never above `top`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn all_tag(
    on: &mut dyn Paint,
    (x, y): (i32, i32),
    (top, floor): (i32, i32),
    placed: &[Option<TagBox>; 4],
) {
    let spot = TagBox {
        x,
        y: y.max(top).min(floor),
        width: label_width(ALL),
    }
    .clear_of(placed, top);
    boxed(on, ALL, (spot.x, spot.y), false, theme::INK);
}

/// AMP's picture of `ctx` in `band`, onto `on`.
/// Out of line, in its own section: inlined into `band`'s caller, the
/// machine outliner would share its calls from bank 1 (ADR 0175).
#[inline(never)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn draw(on: &mut dyn Paint, band: Plot, ctx: &PictureCtx, _anim: &[f32; 6]) {
    let cell = Cell::of(ctx.focus);
    let note = ctx.reference;
    let (top, base) = (band.top + 2_i32, band.bottom() - 13_i32);
    let axis = DbAxis {
        top,
        base,
        range: DB_RANGE,
    };
    let (note_off, window) = window(ctx, &ZOOM, Envelope::Amp);
    let time = TimeAxis {
        left: band.left,
        right: band.right() - 1_i32,
        window,
    };
    let brightness = |focused: bool| if focused { 0.9 } else { 0.5 };
    let mut layers = looks(ctx.sel, ctx.tones.map(|look| look.on)).map(|look| {
        let look = look?;
        let tone = ctx.tones.get(look.tone.index())?.tone;
        let lines = look.handles && !look.dark;
        Some(Layer {
            look,
            env: AmpEnv::of(&tone),
            live: !look.dark && in_range(&tone, note.note),
            gain: tone_gain(&tone, note.velocity, note.note),
            main: DbLine::new(if look.dark {
                dotted(theme::MID, 0.8, 2)
            } else {
                look.stroke()
            }),
            soft: lines.then(|| {
                let stroke = dotted(look.color, brightness(cell == Cell::Soft), 2);
                (DbLine::new(stroke), tone_gain(&tone, note.soft, note.note))
            }),
            octave: (lines && tone.key_bias != 0).then(|| {
                let stroke = dotted(look.color, brightness(cell == Cell::Octave), 4);
                let up = note.note.saturating_add(12);
                (DbLine::new(stroke), tone_gain(&tone, note.velocity, up))
            }),
            handles: look.handles.then(|| {
                let times = Stages::of(tone.amp).handles(note_off);
                Handles::new(time, times, cell.lit(), &look)
            }),
            tail: Tail::default(),
            edge: None,
        })
    });
    let mut sum = DbLine::new(dotted(theme::INK, 0.95, 2));
    let mut sum_tail = Tail::default();
    let sounding = layers.iter().flatten().any(|layer| layer.live);
    let off_x = px(time.x(note_off));
    for x in time.left..=time.right {
        let seconds = time.seconds_at(x);
        let mut column = Column::new(band, x);
        column.set(base, theme::FAINT);
        if x == off_x {
            note_off_line(&mut column, (top, base));
        }
        for slot in &mut layers {
            let Some(layer) = slot else { continue };
            let env = layer.env.at(note_off, seconds);
            let y = layer.main.trace.at(axis, layer.gain * env);
            if let (Some(level), Some(y)) = (layer.look.fill, y) {
                fill(
                    &mut column,
                    (y, fx(base)),
                    shade(layer.look.color, alpha(level)),
                );
            }
            for (line, gain) in [&mut layer.soft, &mut layer.octave].into_iter().flatten() {
                line.at(&mut column, axis, *gain * env);
            }
            layer.main.stroke.at(&mut column, y);
            if let Some(handles) = &mut layer.handles {
                handles.at(&mut column, x, y);
            }
            layer.tail.see(x, y, base);
            layer.edge = y;
        }
        if sounding {
            let y = sum.at(&mut column, axis, total(&layers, note_off, seconds));
            sum_tail.see(x, y, base);
        }
        column.paint(on);
    }
    db_ticks(on, band, axis, false);
    let mut reference: Option<(&Layer, &Handles)> = None;
    let mut placed = [None; 4];
    for slot in &layers {
        let Some(layer) = slot else { continue };
        let color = layer.look.color;
        if let (Some(y), false) = (layer.edge, layer.look.dark) {
            chevron(on, (time.right, px(y)), color);
        }
        if let Some(handles) = &layer.handles {
            handles.draw(on, band, color);
            if reference.is_none() || layer.look.picked {
                reference = Some((layer, handles));
            }
        }
        // On the floor where a curve ends in the window: a fall from on high
        // (a strike on a long window) would put it among the attacks' handles.
        if let Some((x, y)) = layer.tail.0 {
            let ended = x < time.right;
            let floor = if ended { y.max(fx(base - 4_i32)) } else { y };
            let tone = (layer.look.tone, color);
            tone_tag(on, band, tone, (x, floor), None, &mut placed);
        }
    }
    // Under the sum, right of the key's let-go: the tones' tags sit at the
    // window's end, the scale bar over its top.
    if sum_tail.0.is_some() {
        let x = (off_x + 3_i32).min(band.right() - 3_i32 - label_width(ALL));
        let seconds = time.seconds_at(x + label_width(ALL) / 2_i32);
        let y = axis.y(db(total(&layers, note_off, seconds)));
        // A row below the scale bar's words.
        let rows = (band.top + 17_i32, base - 2_i32);
        all_tag(on, (x, px(y) + 10_i32), rows, &placed);
    }
    if let Some((layer, handles)) = reference {
        let at = (band.bottom() - 2_i32, band.right());
        stage_labels(on, band, (handles.xs, cell.lit()), at, layer.look.color);
    }
    let words = readout(ctx, cell);
    if !words.as_str().is_empty() {
        let at = (band.left + 4_i32, band.top + 9_i32);
        boxed(on, words.as_str(), at, false, lit_color(ctx));
    }
    scale_bar(on, band, time, None);
}
