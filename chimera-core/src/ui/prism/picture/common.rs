// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! What every tone picture draws with, ported from the glyph design
//! (`~/dev/reviews/prism-glyphs/tools/src/e-prims.js`):
//!
//! - **light**: five levels a tone's ink may take, added (saturating, per
//!   565 channel) over what lies under it, a column at a time (`Column`,
//!   `Stroke`): the display can't be read back, so a column gathers its
//!   light before it is painted;
//! - **looks**: how each tone draws under the selection, ALL outlines only;
//! - **time**: the window snapped to 0.25 … 60 s with hysteresis (`Zoom`),
//!   its scale bar, and the chevron where a curve runs on;
//! - **dB**: gain `(LEVEL / 127)²` on a 48 dB axis, ticks at −6/−12/−24;
//! - **Hz**: 20 Hz to 20 kHz, log;
//! - **tags**: a tone's letter at its curve's end.
//!
//! Only `log2f`, `exp2f`, `powf`, `sqrtf`, `expf`, `sinf`, `cosf`,
//! `atanf`, `floorf`, `ceilf` and `roundf` of `libm` are linked already: a
//! picture that calls another adds it to bank 1.
//!
//! Each function sits in an explicit `.text.12chimera_core2ui5prism.*`
//! section: `prism_ui`'s glob still places it in bank 2, and LLVM's machine
//! outliner takes nothing from a function with its own section, so no
//! shared helper of it lands in bank 1 (ADR 0175).

use core::sync::atomic::{AtomicU8, Ordering};

use embedded_graphics::pixelcolor::{Rgb565, RgbColor};

use super::Plot;
use crate::addr::Tone;
use crate::dsp::clampf;
use crate::dsp::prism::convert::trunc_i16;
use crate::ui::fmt::FmtBuf;
use crate::ui::prism::ToneSel;
use crate::ui::prism::colour::ink;
use crate::ui::tape_strip::Paint;
use crate::ui::{draw, theme};

// ---------------------------------------------------------------- numbers

/// `value` rounded to a pixel (held to `i16`'s range, NaN is 0).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn px(value: f32) -> i32 {
    i32::from(trunc_i16(libm::roundf(value)))
}

/// Pixel `value` as a float (0 past `i16`'s range).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn fx(value: i32) -> f32 {
    f32::from(i16::try_from(value).unwrap_or(0))
}

// ---------------------------------------------------------------- light

/// How bright a tone's ink draws: full, a line, a glow, a fill, faint
/// (the design's `LV`: 1, 0.55, 0.3, 0.2, 0.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Faint,
    Fill,
    Glow,
    Line,
    Full,
}

impl Level {
    /// The share of the ink, in twentieths.
    pub const fn twentieths(self) -> u16 {
        match self {
            Level::Full => 20,
            Level::Line => 11,
            Level::Glow => 6,
            Level::Fill => 4,
            Level::Faint => 2,
        }
    }
}

/// Channel `channel` at `share` twentieths, rounded.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn scaled(channel: u8, share: u16) -> u8 {
    u8::try_from((u16::from(channel) * share + 10) / 20).unwrap_or(u8::MAX)
}

/// `ink` at `level`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn lit(color: Rgb565, level: Level) -> Rgb565 {
    let share = level.twentieths();
    Rgb565::new(
        scaled(color.r(), share),
        scaled(color.g(), share),
        scaled(color.b(), share),
    )
}

/// `over` added to `under`, each 565 channel held at its top.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn add(under: Rgb565, over: Rgb565) -> Rgb565 {
    let sum = |low: u8, high: u8, top: u8| low.saturating_add(high).min(top);
    Rgb565::new(
        sum(under.r(), over.r(), 31),
        sum(under.g(), over.g(), 63),
        sum(under.b(), over.b(), 31),
    )
}

/// The tallest band's rows: a column holds this many.
pub const COLUMN_ROWS: usize = 160;

/// One column of the band, its light gathered before it is painted:
/// what the design's `add` does to its framebuffer, here a column at a
/// time. Starts on the background.
pub struct Column {
    x: i32,
    top: i32,
    rows: [Rgb565; COLUMN_ROWS],
}

impl Column {
    /// Column `x` of `band`, all background.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn new(band: Plot, x: i32) -> Column {
        Column {
            x,
            top: band.top,
            rows: [theme::BG; COLUMN_ROWS],
        }
    }

    /// Row `y`'s pixel, if the column holds it.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn row(&mut self, y: i32) -> Option<&mut Rgb565> {
        usize::try_from(y - self.top)
            .ok()
            .and_then(|at| self.rows.get_mut(at))
    }

    /// Pixel `y` set to `color` (a tick, an axis).
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn set(&mut self, y: i32, color: Rgb565) {
        if let Some(pixel) = self.row(y) {
            *pixel = color;
        }
    }

    /// `color` at `level` added at `y`.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn add(&mut self, y: i32, color: Rgb565, level: Level) {
        if let Some(pixel) = self.row(y) {
            *pixel = add(*pixel, lit(color, level));
        }
    }

    /// `color` at `level` added on rows `from ..= to` (either order).
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn span(&mut self, (from, to): (i32, i32), color: Rgb565, level: Level) {
        for y in from.min(to)..=from.max(to) {
            self.add(y, color, level);
        }
    }

    /// The column onto `on`: each run of one colour a rect, the
    /// background left as the band was cleared.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn paint(&self, on: &mut dyn Paint) {
        let mut run: Option<(i32, i32, Rgb565)> = None;
        let rows = (self.top..).zip(self.rows.iter().copied());
        for (y, color) in rows.chain(core::iter::once((self.top + 9999_i32, theme::BG))) {
            match run {
                Some((_, _, now)) if now == color => {
                    run = run.map(|(start, _, now)| (start, y, now));
                }
                Some((start, end, now)) => {
                    on.rect(self.x, start, 1, end - start + 1, now);
                    run = (color != theme::BG).then_some((y, y, color));
                }
                None => run = (color != theme::BG).then_some((y, y, color)),
            }
        }
    }
}

/// A curve drawn a column at a time (the design's `curve`): each column
/// covers from the last column's y to its own, so it never breaks. A
/// stroke lights a pixel once, at its brightest (the design's mask).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stroke {
    pub color: Rgb565,
    pub level: Level,
    /// 1 or 2 px.
    pub width: u8,
    /// A glow a pixel each side, on a solid stroke.
    pub glow: Option<Level>,
    /// Dotted: a pixel lit where `(x + y) % dot == 0`.
    pub dot: Option<u8>,
    last: Option<i32>,
}

impl Stroke {
    /// A solid 1 px stroke of `color` at `level`.
    pub const fn new(color: Rgb565, level: Level) -> Stroke {
        Stroke {
            color,
            level,
            width: 1,
            glow: None,
            dot: None,
            last: None,
        }
    }

    /// This stroke `width` px wide.
    pub const fn wide(self, width: u8) -> Stroke {
        Stroke { width, ..self }
    }

    /// This stroke with a glow at `level`.
    pub const fn glowing(self, level: Level) -> Stroke {
        Stroke {
            glow: Some(level),
            ..self
        }
    }

    /// This stroke dotted every `dot` px.
    pub const fn dotted(self, dot: u8) -> Stroke {
        Stroke {
            dot: Some(dot),
            ..self
        }
    }

    /// The stroke's run on `column`, at `y` there (`None`: a gap, which
    /// the next column starts afresh after).
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn at(&mut self, column: &mut Column, y: Option<f32>) {
        let Some(y) = y.filter(|y| y.is_finite()).map(px) else {
            self.last = None;
            return;
        };
        let (low, high) = match self.last {
            Some(last) if last < y => (last + 1_i32, y),
            Some(last) if last > y => (y, last - 1_i32),
            Some(_) | None => (y, y),
        };
        self.last = Some(y);
        let wide = i32::from(self.width.max(1));
        let core = (low - (wide - 1_i32), high);
        let x = column.x;
        let lit_at = |row: i32| match self.dot {
            Some(dot) => (x + row) % i32::from(dot.max(1)) == 0_i32,
            None => true,
        };
        if let (Some(glow), None) = (self.glow, self.dot) {
            for row in (core.0 - 1_i32)..=(core.1 + 1_i32) {
                if row < core.0 || row > core.1 {
                    column.add(row, self.color, glow);
                }
            }
        }
        for row in core.0..=core.1 {
            if lit_at(row) {
                column.add(row, self.color, self.level);
            }
        }
    }
}

/// A dotted outline, every other pixel, from `(left, top)`: an off
/// tone's place (MIX's column, KEYS' row).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn dotted_box(
    on: &mut dyn Paint,
    (left, top): (i32, i32),
    (width, height): (i32, i32),
    color: Rgb565,
) {
    let bottom = top + height - 1_i32;
    let mut x = left;
    while x < left + width {
        on.rect(x, top, 1, 1, color);
        on.rect(x, bottom, 1, 1, color);
        x += 2_i32;
    }
    let mut y = top;
    while y <= bottom {
        on.rect(left, y, 1, 1, color);
        on.rect(left + width - 1_i32, y, 1, 1, color);
        y += 2_i32;
    }
}

/// A right-pointing chevron at `(x, y)`: the curve runs on past the
/// window.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn chevron(on: &mut dyn Paint, (x, y): (i32, i32), color: Rgb565) {
    for step in 0_i32..3_i32 {
        on.rect(x - step, y - step, 1, 1, color);
        on.rect(x - step, y + step, 1, 1, color);
    }
}

// ---------------------------------------------------------------- looks

/// How a tone draws under the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub tone: Tone,
    /// Its ink, or MID for a tone that is off.
    pub color: Rgb565,
    pub level: Level,
    pub width: u8,
    pub glow: Option<Level>,
    /// The fill under its curve: the picked tone's only.
    pub fill: Option<Level>,
    /// An off tone that is picked: a dark dotted ray.
    pub dark: bool,
    pub picked: bool,
    /// Its handles drawn: the picked tone's, or every tone's on ALL.
    pub handles: bool,
}

impl Look {
    /// The look's stroke.
    pub const fn stroke(self) -> Stroke {
        let solid = Stroke::new(self.color, self.level).wide(self.width);
        match (self.dark, self.glow) {
            (true, _) => solid.dotted(2),
            (false, Some(glow)) => solid.glowing(glow),
            (false, None) => solid,
        }
    }
}

/// Each tone's look under `sel`, `on` saying which are on, in draw order
/// (the picked tone last, so brightest on top). Off tones are absent
/// unless picked. On ALL every tone that is on is an outline: full ink,
/// 1 px, no glow and no fill.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn looks(sel: ToneSel, on: [bool; 4]) -> [Option<Look>; 4] {
    let mut out = [None; 4];
    for (slot, (tone, on)) in out.iter_mut().zip(Tone::ALL.into_iter().zip(on)) {
        let picked = sel == ToneSel::One(tone);
        let base = Look {
            tone,
            color: ink(tone),
            level: Level::Line,
            width: 1,
            glow: None,
            fill: None,
            dark: false,
            picked: false,
            handles: false,
        };
        *slot = match (on, picked, sel) {
            (false, true, _) => Some(Look {
                color: theme::MID,
                level: Level::Full,
                dark: true,
                picked: true,
                handles: true,
                ..base
            }),
            (false, false, _) => None,
            (true, _, ToneSel::All) => Some(Look {
                level: Level::Full,
                handles: true,
                ..base
            }),
            (true, true, ToneSel::One(_)) => Some(Look {
                level: Level::Full,
                width: 2,
                glow: Some(Level::Glow),
                fill: Some(Level::Fill),
                picked: true,
                handles: true,
                ..base
            }),
            (true, false, ToneSel::One(_)) => Some(base),
        };
    }
    // The picked tone to the end, the rest kept in tone order.
    let picked = out
        .iter()
        .position(|look| look.is_some_and(|look| look.picked));
    if let Some(tail) = picked.and_then(|at| out.get_mut(at..)) {
        tail.rotate_left(1);
    }
    out
}

/// The tones a window is scaled to: the picked one, or on ALL each tone
/// that is on.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn scale_tones(sel: ToneSel, on: [bool; 4]) -> impl Iterator<Item = Tone> {
    Tone::ALL
        .into_iter()
        .zip(on)
        .filter(move |&(tone, on)| match sel {
            ToneSel::All => on,
            ToneSel::One(picked) => picked == tone,
        })
        .map(|(tone, _)| tone)
}

// ---------------------------------------------------------------- time

/// The windows a time axis snaps to, s. Statics, not consts, here and
/// below: a const table's copy would sit in bank 1's rodata.
/// Its own section: 32 B would merge into `.rodata.cst32`, bank 1's.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".rodata.12chimera_core2ui5prism.picture.zoom")
)]
pub static ZOOM_STEPS: [f32; 8] = [0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0];

/// The step a window needing `need` seconds snaps to, from `current`:
/// the smallest that fits, but `current` kept while it still fits and
/// the need is above 80 % of the step below it (hysteresis).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn snap(need: f32, current: Option<usize>) -> usize {
    let need = need.max(0.01);
    let last = ZOOM_STEPS.len() - 1;
    let fit = ZOOM_STEPS
        .iter()
        .position(|&step| step >= need)
        .unwrap_or(last);
    let Some(now) = current.filter(|&now| now <= last) else {
        return fit;
    };
    let window = ZOOM_STEPS.get(now).copied().unwrap_or(60.0);
    let lower = now
        .checked_sub(1)
        .and_then(|below| ZOOM_STEPS.get(below))
        .copied()
        .unwrap_or(0.0);
    if need <= window && need > lower * 0.8 {
        now
    } else {
        fit
    }
}

/// A picture's window, remembered between frames (one per picture, a
/// static in its module): the hysteresis needs the last step.
pub struct Zoom(AtomicU8);

impl Default for Zoom {
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn default() -> Zoom {
        Zoom::new()
    }
}

impl Zoom {
    /// No window yet: a picture's `static`.
    pub const fn new() -> Zoom {
        Zoom(AtomicU8::new(0))
    }

    /// The window, s, for `need` seconds.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn window(&self, need: f32) -> f32 {
        let stored = self.0.load(Ordering::Relaxed);
        let current = stored.checked_sub(1).map(usize::from);
        let step = snap(need, current);
        let next = u8::try_from(step + 1).unwrap_or(0);
        self.0.store(next, Ordering::Relaxed);
        ZOOM_STEPS.get(step).copied().unwrap_or(60.0)
    }
}

/// One continuous time axis: `window` seconds from `left` to `right`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeAxis {
    pub left: i32,
    pub right: i32,
    pub window: f32,
}

impl TimeAxis {
    /// The column of time `seconds`.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn x(self, seconds: f32) -> f32 {
        fx(self.left) + seconds / self.window * fx(self.right - self.left)
    }

    /// The time at column `x`.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn seconds_at(self, x: i32) -> f32 {
        fx(x - self.left) / fx(self.right - self.left).max(1.0) * self.window
    }
}

/// The lengths a scale bar may stand for, s.
static BAR_LENGTHS: [f32; 12] = [
    0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0,
];

/// The scale bar's length, s: the first at least 22 px long on `axis`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn bar_seconds(axis: TimeAxis) -> f32 {
    BAR_LENGTHS
        .iter()
        .copied()
        .find(|&span| axis.x(span) - fx(axis.left) >= 22.0)
        .unwrap_or(20.0)
}

/// A `1 S`-style scale bar in `band`'s top right corner for `axis`, with
/// `extra` (as `3 TONES`) before it.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn scale_bar(on: &mut dyn Paint, band: Plot, axis: TimeAxis, extra: Option<&str>) {
    let span = bar_seconds(axis);
    let length = px(axis.x(span) - fx(axis.left));
    let mut words = FmtBuf::new();
    if span < 1.0 {
        push_number(&mut words, px(span * 1000.0));
        push_char(&mut words, ' ');
        push_char(&mut words, 'M');
        push_char(&mut words, 'S');
    } else {
        push_number(&mut words, px(span));
        push_char(&mut words, ' ');
        push_char(&mut words, 'S');
    }
    let right = band.right() - 1_i32;
    let (left, y) = (right - length, band.top + 4_i32);
    let width = label_width(words.as_str());
    let extra_width = extra.map_or(0_i32, |extra| label_width(extra) + 8_i32);
    let start = left - 4_i32 - width - extra_width;
    on.rect(start - 2, band.top, right - start + 3, 10, theme::BG);
    on.rect(left, y, length + 1, 1, theme::MID);
    on.rect(left, y - 2, 1, 5, theme::MID);
    on.rect(right, y - 2, 1, 5, theme::MID);
    on.label(words.as_str(), left - 3 - width, y + 4, theme::MID);
    if let Some(extra) = extra {
        on.label(extra, start, y + 4, theme::MID);
    }
}

/// `letter` onto `words`. Characters, not literals: a literal's bytes
/// would sit in bank 1's rodata, as format strings' do.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn push_char(words: &mut dyn core::fmt::Write, letter: char) {
    words.write_char(letter).ok();
}

/// `value` in decimal onto `words`, a `-` before a negative one.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn push_number(words: &mut dyn core::fmt::Write, value: i32) {
    let mut digits = ['0'; 10];
    let mut left = value.unsigned_abs();
    let mut count = 0_usize;
    for slot in &mut digits {
        *slot = char::from_digit(left % 10, 10).unwrap_or('0');
        count += 1;
        left /= 10;
        if left == 0 {
            break;
        }
    }
    if value < 0_i32 {
        push_char(words, '-');
    }
    for slot in digits.iter().take(count).rev() {
        push_char(words, *slot);
    }
}

/// `text`'s width in the label face, 1 px tracked (`Paint::label`'s).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn label_width(text: &str) -> i32 {
    draw::text_width(&theme::FONT_LABEL, text, 1)
}

// ---------------------------------------------------------------- dB

/// A dB axis's depth: 48 dB from its top to its base.
pub const DB_RANGE: f32 = 48.0;

/// The ticks' depths, dB below the top.
pub static DB_TICKS: [i32; 3] = [6, 12, 24];

/// LEVEL `level`'s gain: `(level / 127)²` (tone.rs).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn level_gain(level: u8) -> f32 {
    let share = f32::from(level) / 127.0;
    share * share
}

/// `gain` in dB (−200 for silence).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn db(gain: f32) -> f32 {
    if gain > 0.0 {
        20.0 * core::f32::consts::LOG10_2 * libm::log2f(gain)
    } else {
        -200.0
    }
}

/// A gain axis: 0 dB at `top`, `range` dB down at `base`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DbAxis {
    pub top: i32,
    pub base: i32,
    pub range: f32,
}

impl DbAxis {
    /// The row of `level_db`, held to the axis (and its overshoot).
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn y(self, level_db: f32) -> f32 {
        let depth = clampf(-level_db, -99.0, self.range);
        fx(self.top) + depth / self.range * fx(self.base - self.top)
    }
}

/// A gain-over-time curve on a dB axis, a column at a time (the design's
/// `dbCurve`): before it sounds it sits on the base; once silent after
/// sounding it ends, one column on the base and then nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DbTrace {
    sounded: bool,
    ended: bool,
}

impl DbTrace {
    /// The row at `gain` on `axis`, or `None` once it has ended.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn at(&mut self, axis: DbAxis, gain: f32) -> Option<f32> {
        let level_db = db(gain);
        if level_db > -axis.range {
            self.sounded = true;
            self.ended = false;
            return Some(axis.y(level_db));
        }
        if self.sounded && self.ended {
            return None;
        }
        self.ended = self.sounded;
        Some(fx(axis.base))
    }
}

/// The ticks at −6, −12 and −24 dB on both edges of `band`, numbered at
/// the right edge when `numbers` (the tall pages only).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn db_ticks(on: &mut dyn Paint, band: Plot, axis: DbAxis, numbers: bool) {
    for &depth in DB_TICKS.iter() {
        let y = px(axis.y(-fx(depth)));
        on.rect(band.left, y, 3, 1, theme::MID);
        on.rect(band.right() - 3, y, 3, 1, theme::MID);
        if numbers {
            let mut words = FmtBuf::new();
            push_number(&mut words, -depth);
            let x = band.right() - 5_i32 - label_width(words.as_str());
            on.label(words.as_str(), x, y + 3, theme::MID);
        }
    }
}

/// The left edge of `db_ticks`' numbers on `band`: a tag stays left of it.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn db_numbers_left(band: Plot) -> i32 {
    let mut deepest = FmtBuf::new();
    push_number(&mut deepest, DB_TICKS.last().map_or(0_i32, |&depth| -depth));
    band.right() - 5_i32 - label_width(deepest.as_str())
}

// ---------------------------------------------------------------- Hz

/// The log-Hz axis's ends, Hz.
pub const HZ_LOW: f32 = 20.0;
pub const HZ_HIGH: f32 = 20_000.0;

/// `log2(HZ_HIGH / HZ_LOW)`: the axis's octaves.
const HZ_OCTAVES: f32 = 9.965_784;

/// A log-frequency axis: 20 Hz at `low`, 20 kHz at `high` (rows or
/// columns; `high` below `low` runs up the screen).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HzAxis {
    pub low: i32,
    pub high: i32,
}

impl HzAxis {
    /// Where `hz` falls, held to the axis.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn at(self, hz: f32) -> f32 {
        let octaves = libm::log2f(clampf(hz, HZ_LOW, HZ_HIGH) / HZ_LOW);
        fx(self.low) + octaves / HZ_OCTAVES * fx(self.high - self.low)
    }

    /// The frequency at `at`.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn hz(self, at: f32) -> f32 {
        let span = fx(self.high - self.low);
        let share = if span == 0.0 {
            0.0
        } else {
            (at - fx(self.low)) / span
        };
        HZ_LOW * libm::exp2f(share * HZ_OCTAVES)
    }

    /// Pixels an octave.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn octave(self) -> f32 {
        fx(self.high - self.low) / HZ_OCTAVES
    }
}

// ---------------------------------------------------------------- tags

/// A label's place: its left, its baseline and its width; it covers the
/// rows `y - 8 ..= y - 1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TagBox {
    pub x: i32,
    pub y: i32,
    pub width: i32,
}

impl TagBox {
    /// Whether the two touch: closer than a pixel's gap.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn touches(self, other: TagBox) -> bool {
        self.x <= other.x + other.width
            && other.x <= self.x + self.width
            && self.y - 9_i32 < other.y
            && other.y - 9_i32 < self.y
    }

    /// Moved up above every one of `placed` it touches; where that would
    /// pass `top`'s baseline, down below them instead.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn clear_of(self, placed: &[Option<TagBox>], top: i32) -> TagBox {
        // Each move lands past the tag it touched: rows only go one way.
        let mut up = self;
        while let Some(under) = placed.iter().flatten().find(|tag| tag.touches(up)) {
            up.y = under.y - 9_i32;
        }
        if up.y >= top {
            return up;
        }
        let mut down = self;
        while let Some(over) = placed.iter().flatten().find(|tag| tag.touches(down)) {
            down.y = over.y + 9_i32;
        }
        down
    }
}

/// Tone `tone`'s tag at its curve's end `(x, y)` in `band`: its letter
/// (and `extra`, as its wave) in the label face, right of the end, or
/// left of it where the band runs out; never past the band's right edge;
/// clear of the tags in `placed` (by tone), where it goes in its own.
/// Where it went.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn tone_tag(
    on: &mut dyn Paint,
    band: Plot,
    (tone, color): (Tone, Rgb565),
    (x, y): (i32, f32),
    extra: Option<&str>,
    placed: &mut [Option<TagBox>; 4],
) -> TagBox {
    let spot = stacked_tag(on, band, (tone, color), (x, y), extra, placed.as_slice());
    if let Some(slot) = placed.get_mut(tone.index()) {
        *slot = Some(spot);
    }
    spot
}

/// `tone_tag`, moved up clear of the tags already `placed`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn stacked_tag(
    on: &mut dyn Paint,
    band: Plot,
    (tone, color): (Tone, Rgb565),
    (x, y): (i32, f32),
    extra: Option<&str>,
    placed: &[Option<TagBox>],
) -> TagBox {
    use core::fmt::Write;
    let mut words = FmtBuf::new();
    words.write_str(letter(tone)).ok();
    if let Some(extra) = extra {
        push_char(&mut words, ' ');
        words.write_str(extra).ok();
    }
    let width = label_width(words.as_str());
    let right = x + 3_i32 + width;
    let tag_x = if right > band.right() - 1_i32 {
        x - width - 3_i32
    } else {
        x + 3_i32
    }
    .min(band.right() - 1_i32 - width);
    let spot = TagBox {
        x: tag_x,
        y: (px(y) + 3_i32).clamp(band.top + 8_i32, band.bottom() - 1_i32),
        width,
    }
    .clear_of(placed, band.top + 8_i32);
    on.label(words.as_str(), spot.x, spot.y, color);
    spot
}

/// Tone `tone`'s letter.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn letter(tone: Tone) -> &'static str {
    ToneSel::One(tone).letter()
}
