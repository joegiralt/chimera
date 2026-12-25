// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! WAVE's picture (the glyph design's `G['WAVE']`): ALGO's scope (ADR
//! 0070), one period of the picked tone with every tone traced at the
//! same time scale; beside it the first 150 ms, where a loop holds and a
//! strike falls on its partials and gives its tone back; under both, each
//! tone a spectral line on a ruler over all of COARSE. Close tones print
//! their beat at C4.
//!
//! Each wave is traced from what the engine plays: a table from ALGO's
//! table, a loop from its recipe's harmonics at the tone's pitch, a strike
//! from its partials and noise burst, NOISE from a fixed hash.
//!
//! Each function sits in an explicit `.text.12chimera_core2ui5prism.*`
//! section: `prism_ui`'s glob still places it in bank 2, and LLVM's machine
//! outliner takes nothing from a function with its own section, so no
//! shared helper of it lands in bank 1 (ADR 0175).

use core::f32::consts::TAU;

use embedded_graphics::pixelcolor::Rgb565;

use super::common::{
    Column, Level, Look, Stroke, add, chevron, fx, label_width, letter, lit, looks, push_char,
    push_number, px, tone_tag,
};
use super::{PictureCtx, Plot, ToneLook};
use crate::dsp::algo::waves::Table;
use crate::dsp::clampf;
use crate::dsp::prism::period::LoopRecipe;
use crate::dsp::prism::strike::StrikeRecipe;
use crate::dsp::prism::tone::WaveSource;
use crate::ui::fmt::FmtBuf;
use crate::ui::prism::ToneSel;
use crate::ui::tape_strip::Paint;
use crate::ui::theme;

/// The reference note's pitch, Hz.
pub const C4_HZ: f32 = 261.63;
/// The panel beside the scope: a note's first this many seconds.
pub const PANEL_S: f32 = 0.15;
const SAMPLE_RATE: f32 = 48_000.0;
/// No harmonic or partial is drawn at or past this (the engine's cut).
const TOP_HZ: f32 = 20_000.0;
/// A loop's harmonics the scope traces: past these a 112 px period can't
/// show them.
const HARMONICS: usize = 32;
/// A tall band's top rows, left to the status line's hint.
pub const HINT_ROWS: i32 = 13;
/// The scope's width, px.
const SCOPE_W: i32 = 112;
/// A tone past this many cycles in the scope is drawn as a faint band.
const DENSE_CYCLES: f32 = 12.0;

// ---------------------------------------------------------------- words

/// The words WAVE and PITCH print, one static of bank 2's: as literals
/// their bytes would sit in bank 1's rodata.
static TEXT: [u8; 51] = *b"ONE-SHOTGIVES ITS TONE BACK150 MS100 CT1st8vaT1T2T3";

/// `len` bytes of `TEXT` from `from`.
const fn cut(from: usize, len: usize) -> &'static str {
    let (_, tail) = TEXT.split_at(from);
    let (bytes, _) = tail.split_at(len);
    match core::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => "",
    }
}

static ONE_SHOT: &str = cut(0, 8);
static GIVES_BACK: &str = cut(8, 19);
static PANEL_WORDS: &str = cut(27, 6);
static CENTS_100: &str = cut(33, 6);
pub static SEMITONE: &str = cut(39, 3);
pub static OCTAVE: &str = cut(42, 3);
/// PITCH's stages under its plot, T2 and T3 apart by the release's gap.
pub static STAGES: [&str; 4] = [cut(45, 2), cut(47, 2), "", cut(49, 2)];

// ---------------------------------------------------------------- the waves

/// Tone `look`'s sounding pitch at C4, `cents` off it (RAND's ghosts).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn sounding_hz(look: &ToneLook, cents: f32) -> f32 {
    C4_HZ * libm::exp2f((semitones(look) + cents / 100.0) / 12.0)
}

/// Tone `look`'s offset from the note, semitones (COARSE and FINE).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn semitones(look: &ToneLook) -> f32 {
    f32::from(look.tone.coarse) + f32::from(look.tone.fine) / 100.0
}

/// The design's hash: a fixed value in −1..=1 for sample `index`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn hash(seed: u32, index: i32) -> f32 {
    let mut word = seed
        .wrapping_mul(374_761_393)
        .wrapping_add(index.cast_unsigned().wrapping_mul(668_265_263));
    word = (word ^ (word >> 13_u32)).wrapping_mul(1_274_126_177);
    word ^= word >> 16_u32;
    // The top 16 bits, exact in an f32.
    let top = u16::try_from(word >> 16_u32).unwrap_or(u16::MAX);
    f32::from(top) / 32_767.5 - 1.0
}

/// The sample index at `seconds`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn sample_index(seconds: f32) -> i32 {
    px(seconds * SAMPLE_RATE)
}

/// The fractional part of `turns`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn fract(turns: f32) -> f32 {
    turns - libm::floorf(turns)
}

/// What a wave is traced from.
#[derive(Clone, Copy, Debug)]
pub enum Shape {
    /// One of ALGO's tables, its first mip.
    Table(&'static Table),
    /// A loop recipe's harmonics at the tone's pitch, `levels[k]` the
    /// (k+1)th, scaled so the period peaks at 1.
    Loop {
        levels: [f32; HARMONICS],
        scale: f32,
    },
    Strike(&'static StrikeRecipe),
    Noise,
}

/// Recipe `recipe`'s level for harmonic `number` at `hz` (period.rs's).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn recipe_level(recipe: &LoopRecipe, number: usize, hz: f32) -> f32 {
    match recipe {
        LoopRecipe::Harmonics(pairs) => pairs
            .iter()
            .filter(|(at, _)| usize::from(*at) == number)
            .map(|(_, level)| level)
            .sum(),
        LoopRecipe::Vowel(formants) => formants
            .iter()
            .map(|formant| {
                let away = (hz - formant.hz) / formant.width_hz;
                formant.gain * libm::expf(-(away * away))
            })
            .sum(),
    }
}

/// The sum of `levels` as sines at `phase` (turns): one sine and cosine,
/// the rest by the Chebyshev recurrence.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn harmonic_sum(levels: &[f32; HARMONICS], phase: f32) -> f32 {
    let angle = TAU * phase;
    let twice_cos = 2.0 * libm::cosf(angle);
    let (mut before, mut now) = (0.0_f32, libm::sinf(angle));
    let mut sum = 0.0_f32;
    for level in levels {
        sum += level * now;
        (before, now) = (now, twice_cos * now - before);
    }
    sum
}

impl Shape {
    /// The shape of `source` for a note at `hz`.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn of(source: WaveSource, hz: f32) -> Shape {
        match source {
            WaveSource::Table(id) => Shape::Table(id.table(0)),
            WaveSource::Loop(recipe) => {
                let mut levels = [0.0_f32; HARMONICS];
                for (number, level) in (1_u16..).zip(levels.iter_mut()) {
                    let at = f32::from(number) * hz;
                    if at >= TOP_HZ {
                        break;
                    }
                    *level = recipe_level(recipe, usize::from(number), at);
                }
                let peak = (0_i32..64_i32)
                    .map(|step| harmonic_sum(&levels, fx(step) / 64.0).abs())
                    .fold(0.0_f32, f32::max);
                let scale = if peak > 0.0 { 1.0 / peak } else { 0.0 };
                Shape::Loop { levels, scale }
            }
            WaveSource::Strike(recipe) => Shape::Strike(recipe),
            WaveSource::Noise => Shape::Noise,
        }
    }

    /// The wave at `hz`, `seconds` into the note, in −1..=1.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn at(&self, hz: f32, seconds: f32) -> f32 {
        match self {
            Shape::Table(table) => {
                let at = usize::try_from(px(libm::floorf(fract(hz * seconds) * 256.0)))
                    .unwrap_or(0)
                    .min(255);
                f32::from(table.get(at).copied().unwrap_or(0)) / 32_767.0
            }
            Shape::Loop { levels, scale } => harmonic_sum(levels, fract(hz * seconds)) * scale,
            Shape::Strike(recipe) => strike_at(recipe, hz, seconds),
            Shape::Noise => hash(7, sample_index(seconds)),
        }
    }
}

/// A strike's sound at `hz`, `seconds` in: its partials falling and its
/// noise burst, as the design normalises them.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn strike_at(recipe: &StrikeRecipe, hz: f32, seconds: f32) -> f32 {
    let mut sum = 0.0_f32;
    let mut norm = recipe.noise_level;
    for partial in recipe.partials {
        norm += partial.level;
        if partial.ratio * hz < TOP_HZ {
            let fall = libm::expf(-seconds / partial.decay_s);
            sum += partial.level * fall * libm::sinf(TAU * fract(partial.ratio * hz * seconds));
        }
    }
    let burst = libm::expf(-seconds / recipe.noise_decay_s);
    sum += recipe.noise_level * burst * hash(91, sample_index(seconds));
    if norm > 0.0 {
        clampf(sum / norm * 1.6, -1.0, 1.0)
    } else {
        0.0
    }
}

/// How loud `source` is `seconds` into its note, 0–1: a loop 1; a strike
/// its partials' energy until it ends, then 0.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn strike_fall(source: WaveSource, seconds: f32) -> f32 {
    let WaveSource::Strike(recipe) = source else {
        return 1.0;
    };
    if seconds > recipe.len_s {
        return 0.0;
    }
    let (mut energy, mut norm) = (0.0_f32, 0.0_f32);
    for partial in recipe.partials {
        let level = partial.level * libm::expf(-seconds / partial.decay_s);
        energy += level * level;
        norm += partial.level * partial.level;
    }
    if norm > 0.0 {
        libm::sqrtf(energy / norm)
    } else {
        0.0
    }
}

// ---------------------------------------------------------------- the layout

/// Where WAVE's parts lie in its band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// The scope's and the panel's top and base rows, and the scope's
    /// centre line.
    pub top: i32,
    pub base: i32,
    pub mid: i32,
    /// The scope's half height.
    pub half: f32,
    /// The scope's columns, inclusive.
    pub scope: (i32, i32),
    /// The 150 ms panel's columns, inclusive.
    pub panel: (i32, i32),
    /// The ruler's rows, inclusive.
    pub ruler: (i32, i32),
    /// The ruler's ends, columns.
    pub ruler_x: (i32, i32),
    /// The strike's note's baseline, when a strike is picked.
    pub note: Option<i32>,
}

impl Layout {
    /// WAVE's layout in `band`, the picked tone a strike or not.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn of(band: Plot, strike: bool) -> Layout {
        let (left, right) = (band.left, band.right() - 1_i32);
        let bottom = band.bottom() - 1_i32;
        let head = band.top + if band.tall() { HINT_ROWS } else { 0_i32 };
        let top = head + if strike { 15_i32 } else { 2_i32 };
        let base = bottom - 12_i32;
        let scope_right = left + SCOPE_W;
        Layout {
            top,
            base,
            mid: px(fx(top + base) / 2.0),
            half: fx(base - top) / 2.0 - 1.0,
            scope: (left, scope_right),
            panel: (scope_right + 6_i32, right),
            ruler: (bottom - 8_i32, bottom),
            ruler_x: (left + 2_i32, right - 2_i32),
            note: strike.then_some(head + 8_i32),
        }
    }
}

/// The ruler: all of COARSE (±48 st), or ±100 ct about `centre` zoomed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ruler {
    pub left: i32,
    pub right: i32,
    /// The semitone at the middle.
    pub centre: f32,
    /// Semitones from the middle to an end.
    pub span: f32,
}

impl Ruler {
    /// The column of `semitones`.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn x(self, semitones: f32) -> f32 {
        fx(self.left + self.right) / 2.0
            + (semitones - self.centre) / self.span * fx(self.right - self.left) / 2.0
    }
}

// ---------------------------------------------------------------- drawing helpers

/// `color` at `level` as it lands on the background.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn on_bg(color: Rgb565, level: Level) -> Rgb565 {
    add(theme::BG, lit(color, level))
}

/// A line from `from` to `to` in `color`, every `dot`th pixel lit
/// (1: solid): the design's `line`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn ray(on: &mut dyn Paint, from: (i32, i32), to: (i32, i32), color: Rgb565, dot: i32) {
    let (mut x, mut y) = from;
    let (dx, dy) = ((to.0 - x).abs(), -(to.1 - y).abs());
    let step_x = if x < to.0 { 1_i32 } else { -1_i32 };
    let step_y = if y < to.1 { 1_i32 } else { -1_i32 };
    let (mut error, mut count) = (dx + dy, 0_i32);
    loop {
        if count % dot.max(1_i32) == 0_i32 {
            on.rect(x, y, 1, 1, color);
        }
        count += 1_i32;
        if (x, y) == to {
            break;
        }
        let twice = 2_i32 * error;
        if twice >= dy {
            error += dy;
            x += step_x;
        }
        if twice <= dx {
            error += dx;
            y += step_y;
        }
    }
}

/// `text` on a cleared box at baseline `y`, from `x` (or ending there,
/// `right`, the box too: `x` may be the band's last column): legible
/// over light.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn box_text(on: &mut dyn Paint, text: &str, (x, y): (i32, i32), right: bool, color: Rgb565) {
    let width = label_width(text);
    let left = if right { x - width } else { x };
    let end = if right {
        x + 1_i32
    } else {
        left + width + 2_i32
    };
    on.rect(left - 1_i32, y - 7_i32, end - left + 1_i32, 9, theme::BG);
    on.label(text, left, y, color);
}

/// A ± the label face's size at `(x, y)` (baseline), 5 px wide: the face
/// has none. Its advance.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn plus_minus(on: &mut dyn Paint, (x, y): (i32, i32), color: Rgb565) -> i32 {
    on.rect(x, y - 4_i32, 5, 1, color);
    on.rect(x + 2_i32, y - 6_i32, 1, 5, color);
    on.rect(x, y, 5, 1, color);
    7
}

/// The fill between a curve at `y` and row `mid`, both ends left out.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn fill_between(column: &mut Column, y: f32, mid: i32, color: Rgb565, level: Level) {
    let row = px(y);
    let (low, high) = (row.min(mid), row.max(mid));
    if high - low > 1_i32 {
        column.span((low + 1_i32, high - 1_i32), color, level);
    }
}

// ---------------------------------------------------------------- the picture

/// One tone's traces.
struct Trace {
    look: Look,
    tone: ToneLook,
    hz: f32,
    shape: Shape,
    /// The scope's height for this tone, px.
    amp: f32,
    /// Its share of the panel's height (LEVEL, at least a quarter).
    share: f32,
    /// Past `DENSE_CYCLES` in the scope: a faint band.
    dense: bool,
    scope: Stroke,
    ghosts: Option<[Stroke; 2]>,
    panel: Stroke,
    /// The panel's last column above its base, and its row there.
    last_up: Option<(i32, f32)>,
    /// The panel's row at its tag's column, and at its end (a loop's).
    at_tag: Option<f32>,
    at_end: Option<f32>,
}

/// The stroke a trace draws with: the look's, wide and glowing only while
/// the picked tone's scope is lit.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn trace_stroke(look: Look, lit_scope: bool) -> Stroke {
    if look.picked && !look.dark && !lit_scope {
        Stroke::new(look.color, look.level)
    } else {
        look.stroke()
    }
}

/// `B/C 2.0 HZ`: the beat `hz` between tones `low` and `high`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn beat_words(words: &mut FmtBuf, (low, high): (&str, &str), hz: f32) {
    use core::fmt::Write;
    words.write_str(low).ok();
    push_char(words, '/');
    words.write_str(high).ok();
    push_char(words, ' ');
    if hz < 10.0 {
        let tenths = px(hz * 10.0);
        push_number(words, tenths / 10_i32);
        push_char(words, '.');
        push_number(words, tenths % 10_i32);
    } else {
        push_number(words, px(hz));
    }
    push_char(words, ' ');
    push_char(words, 'H');
    push_char(words, 'Z');
}

/// WAVE's picture of `ctx` in `band`, onto `on`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
// Out of line: inlined into `ask_in`, which has no section of its own,
// its code would be outlined into bank 1.
#[inline(never)]
pub fn draw(on: &mut dyn Paint, band: Plot, ctx: &PictureCtx, _anim: &[f32; 6]) {
    let focus = ctx.focus;
    let picked = match ctx.sel {
        ToneSel::One(tone) => ctx.tones.get(tone.index()).copied(),
        ToneSel::All => None,
    };
    let strike = picked.is_some_and(|tone| tone.on && tone.tone.wave.is_strike());
    let lay = Layout::of(band, strike);
    let lit_scope = focus <= 1;
    let order = looks(ctx.sel, ctx.tones.map(|tone| tone.on));
    let tone_of = |look: &Look| ctx.tones.get(look.tone.index()).copied();
    let lowest = order
        .iter()
        .flatten()
        .filter(|look| !look.dark)
        .filter_map(tone_of)
        .map(|tone| sounding_hz(&tone, 0.0))
        .fold(C4_HZ, f32::min);
    let window = 1.0 / picked.map_or(lowest, |tone| sounding_hz(&tone, 0.0));
    let mut traces: [Option<Trace>; 4] = order.map(|look| {
        let look = look?;
        let tone = tone_of(&look)?;
        let hz = sounding_hz(&tone, 0.0);
        let share = (f32::from(tone.tone.level) / 127.0).max(0.25);
        let rand = look.picked && !look.dark && tone.tone.random > 0;
        Some(Trace {
            look,
            tone,
            hz,
            shape: Shape::of(tone.tone.wave.source(), hz),
            amp: lay.half * 0.9 * share,
            share,
            dense: hz * window > DENSE_CYCLES && !look.picked,
            scope: trace_stroke(look, lit_scope),
            ghosts: rand.then_some([Stroke::new(look.color, Level::Fill); 2]),
            panel: trace_stroke(look, lit_scope),
            last_up: None,
            at_tag: None,
            at_end: None,
        })
    });
    let zoom = picked.filter(|_| focus == 3 || focus == 5);
    let ruler = Ruler {
        left: lay.ruler_x.0,
        right: lay.ruler_x.1,
        centre: zoom.map_or(0.0, |tone| f32::from(tone.tone.coarse)),
        span: if zoom.is_some() { 1.0 } else { 48.0 },
    };
    let halo = rand_halo(&traces, ruler);
    for x in band.left..band.right() {
        let mut column = Column::new(band, x);
        scope_column(&mut column, x, &lay, window, &mut traces);
        panel_column(&mut column, x, &lay, &mut traces);
        if let Some((from, to, color)) = halo
            && from <= x
            && x <= to
        {
            column.span(lay.ruler, color, Level::Fill);
        }
        column.paint(on);
    }
    panel_ends(on, band, &lay, &traces);
    beats(on, &lay, &traces);
    if let Some(y) = lay.note {
        let width = label_width(ONE_SHOT);
        on.label(ONE_SHOT, band.left, y, theme::MID);
        on.rect(band.left + width + 3_i32, y - 3_i32, 1, 1, theme::MID);
        on.label(GIVES_BACK, band.left + width + 7_i32, y, theme::MID);
    }
    draw_ruler(on, &lay, ruler, &traces, (zoom.is_some(), focus >= 2));
}

/// The picked tone's RAND halo on `ruler`: its columns, inclusive, and
/// its ink.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn rand_halo(traces: &[Option<Trace>; 4], ruler: Ruler) -> Option<(i32, i32, Rgb565)> {
    let trace = traces
        .iter()
        .flatten()
        .find(|trace| trace.ghosts.is_some())?;
    let at = ruler.x(semitones(&trace.tone));
    let width = fx(ruler.right - ruler.left) / 2.0 / ruler.span;
    let reach = (f32::from(trace.tone.tone.random) / 100.0 * width).max(1.0);
    Some((px(at - reach), px(at + reach), trace.look.color))
}

/// Column `x` of the scope: every tone's period at the picked tone's time
/// scale over a dotted centre line.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn scope_column(
    column: &mut Column,
    x: i32,
    lay: &Layout,
    window: f32,
    traces: &mut [Option<Trace>; 4],
) {
    let (left, right) = lay.scope;
    if x < left || x > right {
        return;
    }
    if (x - left) % 2_i32 == 0_i32 {
        column.set(lay.mid, theme::FAINT);
    }
    let seconds = fx(x - left) / fx(right - left) * window;
    let mid = fx(lay.mid);
    // A loop's sample can overshoot full scale: held to the scope.
    let held = |y: f32| y.max(fx(lay.top)).min(fx(lay.base));
    for trace in traces.iter_mut().flatten() {
        if trace.dense {
            let band = (px(mid - trace.amp) + 1_i32, px(mid + trace.amp) - 1_i32);
            column.span(band, trace.look.color, Level::Faint);
            continue;
        }
        let y = held(mid - trace.amp * trace.shape.at(trace.hz, seconds));
        if let Some(fill) = trace.look.fill {
            fill_between(column, y, lay.mid, trace.look.color, fill);
        }
        if let Some(ghosts) = &mut trace.ghosts {
            for (at, ghost) in ghosts.iter_mut().enumerate() {
                let sign = if at == 0 { 1.0_f32 } else { -1.0_f32 };
                let hz = sounding_hz(&trace.tone, sign * f32::from(trace.tone.tone.random));
                ghost.at(
                    column,
                    Some(held(mid - trace.amp * trace.shape.at(hz, seconds))),
                );
            }
        }
        trace.scope.at(column, Some(y));
    }
}

/// Column `x` of the 150 ms panel: each tone's loudness, a strike's fall
/// until it ends.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn panel_column(column: &mut Column, x: i32, lay: &Layout, traces: &mut [Option<Trace>; 4]) {
    let (left, right) = lay.panel;
    if x < left || x > right {
        return;
    }
    column.set(lay.base, theme::FAINT);
    if x == left {
        for y in (lay.top..=lay.base).step_by(2) {
            column.set(y, theme::FAINT);
        }
    }
    let height = fx(lay.base - lay.top - 2_i32);
    for trace in traces.iter_mut().flatten() {
        let fall = panel_fall(trace, x, lay.panel);
        let y = (fall > 0.0 || panel_fall(trace, x - 1_i32, lay.panel) > 0.0)
            .then(|| fx(lay.base) - trace.share * fall * height);
        trace.panel.at(column, y);
        if let Some(y) = y.filter(|&y| y < fx(lay.base - 1_i32)) {
            trace.last_up = Some((x, y));
        }
        if x == right - 10_i32 {
            trace.at_tag = y;
        }
        if x == right {
            trace.at_end = y;
        }
    }
}

/// Tone `trace`'s loudness at the panel's column `x`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn panel_fall(trace: &Trace, x: i32, (left, right): (i32, i32)) -> f32 {
    let seconds = fx(x - left) / fx(right - left).max(1.0) * PANEL_S;
    strike_fall(trace.tone.tone.wave.source(), seconds)
}

/// The panel's ends: a loop runs on past it, tagged near the edge; a
/// strike is tagged where it ends. Its `150 MS`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn panel_ends(on: &mut dyn Paint, band: Plot, lay: &Layout, traces: &[Option<Trace>; 4]) {
    let right = lay.panel.1;
    let mut placed = [None; 4];
    for trace in traces.iter().flatten() {
        let tone = (trace.look.tone, trace.look.color);
        if trace.tone.tone.wave.is_strike() {
            // Still sounding at the panel's end, the tag goes left of the end
            // and under it: the fall is higher to its left.
            if let Some((x, y)) = trace.last_up {
                let under = if x >= right - 1_i32 { 7.0 } else { 0.0 };
                tone_tag(on, band, tone, (x, y + under), None, &mut placed);
            }
            continue;
        }
        if let Some(y) = trace.at_end {
            chevron(on, (right, px(y)), trace.look.color);
        }
        if let Some(y) = trace.at_tag {
            tone_tag(on, band, tone, (right - 10_i32, y - 5.0), None, &mut placed);
        }
    }
    box_text(on, PANEL_WORDS, (right, lay.base - 2_i32), true, theme::MID);
}

/// The beat between tones less than a semitone apart, at C4: at most two,
/// in tone order.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn beats(on: &mut dyn Paint, lay: &Layout, traces: &[Option<Trace>; 4]) {
    let mut live: [Option<&Trace>; 4] = [None; 4];
    let lit = traces.iter().flatten().filter(|trace| !trace.look.dark);
    for (slot, trace) in live.iter_mut().zip(lit) {
        *slot = Some(trace);
    }
    live.sort_unstable_by_key(|trace| trace.map_or(9, |trace| trace.look.tone.index()));
    let mut row = 0_i32;
    for (at, first) in live.iter().flatten().enumerate() {
        for second in live.iter().flatten().skip(at + 1) {
            let apart = (first.hz - second.hz).abs();
            let close = (semitones(&first.tone) - semitones(&second.tone)).abs() < 1.0;
            if !close || apart <= 0.01 || row >= 2_i32 {
                continue;
            }
            let mut words = FmtBuf::new();
            let names = (letter(first.look.tone), letter(second.look.tone));
            beat_words(&mut words, names, apart);
            let at = (lay.scope.0 + 1_i32, lay.top + 8_i32 + row * 9_i32);
            box_text(on, words.as_str(), at, false, theme::INK2);
            row += 1_i32;
        }
    }
}

/// A tick on the ruler at `x`: tall and MID at the centre, else short and
/// faint.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn ruler_tick(on: &mut dyn Paint, x: i32, bottom: i32, centre: bool) {
    let (from, color) = if centre {
        (bottom - 5_i32, theme::MID)
    } else {
        (bottom - 2_i32, theme::FAINT)
    };
    on.rect(x, from, 1, bottom - from + 1_i32, color);
}

/// The ruler under the scope and panel: its ticks, each tone's line
/// leaning with KEYF (RAND's halo is painted with the columns), a picked
/// strike's partials.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn draw_ruler(
    on: &mut dyn Paint,
    lay: &Layout,
    ruler: Ruler,
    traces: &[Option<Trace>; 4],
    (zoom, lit_ruler): (bool, bool),
) {
    let (top, bottom) = lay.ruler;
    if zoom {
        for half_steps in -2_i32..=2_i32 {
            let cents = half_steps * 50_i32;
            let x = px(ruler.x(ruler.centre + fx(cents) / 100.0));
            ruler_tick(on, x, bottom, cents == 0_i32);
        }
        let (x, y) = (lay.scope.0 + 1_i32, top - 2_i32);
        on.rect(
            x - 1_i32,
            y - 7_i32,
            label_width(CENTS_100) + 10_i32,
            9,
            theme::BG,
        );
        let advance = plus_minus(on, (x, y), theme::MID);
        on.label(CENTS_100, x + advance, y, theme::MID);
    } else {
        for octave in -4_i32..=4_i32 {
            let x = px(ruler.x(fx(octave * 12_i32)));
            ruler_tick(on, x, bottom, octave == 0_i32);
        }
    }
    for trace in traces.iter().flatten() {
        let look = trace.look;
        let at = semitones(&trace.tone);
        let x = ruler.x(at);
        if x < fx(ruler.left - 1_i32) || x > fx(ruler.right + 1_i32) {
            if look.picked {
                let edge = if x < fx(ruler.left) {
                    ruler.left + 2_i32
                } else {
                    ruler.right
                };
                chevron(on, (edge, top + 4_i32), look.color);
            }
            continue;
        }
        let lean = px((f32::from(trace.tone.tone.key_follow) - 100.0) / 100.0 * 4.0);
        let dot = if look.dark { 2_i32 } else { 1_i32 };
        let foot = px(x);
        ray(
            on,
            (foot, bottom),
            (foot + lean, top),
            on_bg(look.color, look.level),
            dot,
        );
        if look.picked && lit_ruler {
            let ink = on_bg(look.color, Level::Full);
            ray(
                on,
                (foot + 1_i32, bottom),
                (foot + 1_i32 + lean, top),
                ink,
                1,
            );
        }
        if let (true, false, WaveSource::Strike(recipe)) =
            (look.picked, zoom, trace.tone.tone.wave.source())
        {
            for partial in recipe.partials.iter().skip(1) {
                let tick = px(ruler.x(at + 12.0 * libm::log2f(partial.ratio)));
                if tick <= ruler.right {
                    on.rect(tick, top, 1, 3, look.color);
                }
            }
        }
    }
}
