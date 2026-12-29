// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! FILTER's picture (the glyph design's `G['FILTER']`, after the
//! FilterResponse plot): every tone's exact 2-pole SVF on the log-Hz axis
//! at the cutoff a held C4 at velocity 100 settles on, filled as bright as
//! the tone is loud held; for the picked tone the envelope's peak and
//! velocity 1 as dotted ghosts, the F.ENV, F.VEL and KEYF marks above and
//! the dotted cutoff marker. On ALL every tone is an outline. Drawn with
//! `common`'s axes and light; the marks and words on top.

use core::fmt::Write;

use embedded_graphics::pixelcolor::Rgb565;

use super::common::{
    self, Column, HzAxis, Level, Look, Stroke, fx, label_width, level_gain, looks, px,
};
use super::{PictureCtx, Plot, ToneLook};
use crate::dsp::clampf;
use crate::dsp::prism::svf::{FilterMode, damping_of, gain_of};
use crate::hw::SAMPLE_RATE_HZ;
use crate::ui::fmt::FmtBuf;
use crate::ui::prism::ToneSel;
use crate::ui::tape_strip::Paint;
use crate::ui::theme;

/// The picture's words, end to end: bank 2's (a literal is bank 1's).
static TEXT: [u8; 4] = *b"+ dB";

/// `len` bytes of `text` from `from`: a picture's words, cut from its
/// own static.
pub(super) const fn cut(text: &'static [u8], from: usize, len: usize) -> &'static str {
    let (_, tail) = text.split_at(from);
    let (bytes, _) = tail.split_at(len);
    match core::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => "",
    }
}

static PLUS: &str = cut(&TEXT, 0, 1);
static DB: &str = cut(&TEXT, 1, 3);

/// The level axis: +18 dB at the plot's top, −36 dB at its base.
const TOP_DB: f32 = 18.0;
const BASE_DB: f32 = -36.0;

/// The plot's top below the band's: the marks' rows.
const MARKS_H: i32 = 10;

/// The ticks on the base, Hz.
static TICKS_HZ: [f32; 3] = [100.0, 1_000.0, 10_000.0];

/// FILTER's picture of `ctx` in `band`, onto `on`.
#[inline(never)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn draw(on: &mut dyn Paint, band: Plot, ctx: &PictureCtx, _anim: &[f32; 6]) {
    let axes = Axes::of(band);
    let velocity = f32::from(ctx.reference.velocity) / 127.0;
    let shown = looks(ctx.sel, ctx.tones.map(|tone| tone.on));
    let mut curves = shown.map(|look| look.and_then(|look| Curve::of(look, ctx, velocity)));
    let picked = curves
        .iter()
        .flatten()
        .find(|curve| curve.look.picked && curve.response.mode != FilterMode::Off)
        .map(|curve| Picked::of(curve, velocity, axes));
    let mut ghosts = picked.map_or([None, None], |picked| picked.ghosts(ctx.focus));
    let zero = px(axes.y(0.0));
    let ticks = TICKS_HZ.map(|hz| px(axes.hz.at(hz)));
    let tag_x = axes.right - 8_i32;
    let mut marker_y = None;
    for x in band.left..=axes.right {
        let mut column = Column::new(band, x);
        column.set(zero, theme::FAINT);
        if ticks.contains(&x) {
            for y in (axes.bottom - 2_i32)..=axes.bottom {
                column.set(y, theme::FAINT);
            }
        }
        let warped = warp(axes.hz.hz(fx(x)));
        for curve in curves.iter_mut().flatten() {
            let level_db = curve.response.db(warped);
            let y = axes.y(level_db);
            if let Some(fill) = curve.fill
                && px(y) < axes.bottom
            {
                column.span((px(y) + 1_i32, axes.bottom), curve.look.color, fill);
            }
            curve.stroke.at(&mut column, Some(y));
            if level_db > curve.peak.0 {
                curve.peak = (level_db, x);
            }
            if x == tag_x {
                curve.tag_y = y;
            }
            if curve.look.picked && picked.is_some_and(|picked| picked.marker_x == x) {
                marker_y = Some(px(y));
            }
        }
        for (response, stroke) in ghosts.iter_mut().flatten() {
            stroke.at(&mut column, Some(axes.y(response.db(warped))));
        }
        column.paint(on);
    }
    let mut placed = [None; 4];
    for curve in curves.iter().flatten() {
        curve.words(on, band, axes, &mut placed);
    }
    if let (Some(picked), Some(marker_y)) = (picked, marker_y) {
        picked.marks(on, ctx.focus, axes);
        picked.marker(on, (marker_y, ctx.focus), axes);
    }
}

/// A filled disc of radius `radius` at `(x, y)` (the design's `disc`: a
/// pixel in where `d² ≤ r² + 0.6 r`), a run a row.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub(super) fn disc(on: &mut dyn Paint, (x, y): (i32, i32), radius: i32, color: Rgb565) {
    let inside =
        |dx: i32, dy: i32| 5_i32 * (dx * dx + dy * dy) <= 5_i32 * radius * radius + 3_i32 * radius;
    for row in -radius..=radius {
        let mut half = 0_i32;
        while half < radius && inside(half + 1_i32, row) {
            half += 1_i32;
        }
        on.rect(x - half, y + row, 2_i32 * half + 1_i32, 1, color);
    }
}

/// `text` on a cleared box, so it reads over light (the design's
/// `boxText`): its left at `x`, or its centre when `centred`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub(super) fn box_label(
    on: &mut dyn Paint,
    text: &str,
    (x, y): (i32, i32),
    centred: bool,
    color: Rgb565,
) {
    let width = label_width(text);
    let left = if centred { x - width / 2_i32 } else { x };
    on.rect(left - 1_i32, y - 7_i32, width + 3_i32, 9, theme::BG);
    on.label(text, left, y, color);
}

/// `text` boxed with its right edge at `x`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub(super) fn box_label_right(on: &mut dyn Paint, text: &str, (x, y): (i32, i32), color: Rgb565) {
    box_label(on, text, (x - label_width(text), y), false, color);
}

/// The plot: log Hz across, +18 … −36 dB down from below the marks.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Axes {
    hz: HzAxis,
    /// The last column.
    right: i32,
    top: i32,
    /// The last row.
    bottom: i32,
}

impl Axes {
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn of(band: Plot) -> Axes {
        let right = band.right() - 1_i32;
        Axes {
            hz: HzAxis {
                low: band.left,
                high: right,
            },
            right,
            top: band.top + MARKS_H,
            // A row clear of the band's end: a glow lights the row under.
            bottom: band.bottom() - 2_i32,
        }
    }

    /// The row of `level_db`, held to the plot.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn y(self, level_db: f32) -> f32 {
        let share = (TOP_DB - level_db) / (TOP_DB - BASE_DB);
        clampf(
            fx(self.top) + share * fx(self.bottom - self.top),
            fx(self.top),
            fx(self.bottom),
        )
    }
}

/// `tan(π f / fs)`, `hz` held under Nyquist: the SVF's warp, as sin over
/// cos (`svf::gain_of`'s way, no `tanf`).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn warp(hz: f32) -> f32 {
    let angle = core::f32::consts::PI * hz.min(SAMPLE_RATE_HZ * 0.499) / SAMPLE_RATE_HZ;
    libm::sinf(angle) / libm::cosf(angle)
}

/// A tone's filter at one cutoff, as `svf.rs` runs it: TPT, damping
/// 2 − 1.96 × RESO, its raw LP, BP and HP outputs.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Response {
    mode: FilterMode,
    gain: f32,
    damping: f32,
}

impl Response {
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn of(look: &ToneLook, cutoff_hz: f32) -> Response {
        Response {
            mode: look.tone.filter,
            gain: gain_of(cutoff_hz),
            damping: damping_of(f32::from(look.tone.reso) / 100.0),
        }
    }

    /// The level, dB, at warped frequency `warped` (`warp`).
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn db(self, warped: f32) -> f32 {
        let ratio = warped / self.gain;
        let square = ratio * ratio;
        let numerator = match self.mode {
            FilterMode::Off => return 0.0,
            FilterMode::Lp => 1.0_f32,
            FilterMode::Bp => square,
            FilterMode::Hp => square * square,
        };
        let pole = 1.0_f32 - square;
        let denominator = pole * pole + self.damping * self.damping * square;
        let power = numerator.max(1e-12) / denominator.max(1e-9);
        10.0_f32 * core::f32::consts::LOG10_2 * libm::log2f(power)
    }
}

/// Tone `look`'s cutoff at envelope level `env` and velocity `velocity`
/// (0 … 1), at C4 (`tone.rs`'s `cutoff_hz`: KEYF is 0 there).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn cutoff_at(look: &ToneLook, env: f32, velocity: f32) -> f32 {
    let tone = &look.tone;
    let octaves = (env * f32::from(tone.filter_env) + velocity * f32::from(tone.filter_vel)) / 20.0;
    tone.cutoff * libm::exp2f(octaves)
}

/// The filter envelope's sustain, 0 … 1.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn sustain(look: &ToneLook) -> f32 {
    f32::from(look.mods.filter_env.sustain) / 127.0
}

/// Tone `look`'s gain held at velocity `velocity`: LEVEL², its velocity
/// share, PAN's mono trim (`kern.rs` sums the pan gains) and A.SUS; a
/// strike has ended by then.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub(super) fn held_gain(look: &ToneLook, velocity: f32) -> f32 {
    let tone = &look.tone;
    if tone.wave.is_strike() {
        return 0.0;
    }
    let by_velocity = 1.0_f32 - f32::from(tone.amp_vel) / 100.0 * (1.0_f32 - velocity);
    let place = (clampf(f32::from(tone.pan) / 64.0, -1.0, 1.0) + 1.0_f32) / 2.0;
    let angle = place * core::f32::consts::FRAC_PI_2;
    let trim = (libm::cosf(angle) + libm::sinf(angle)) * core::f32::consts::FRAC_1_SQRT_2;
    let held = f32::from(tone.amp.sustain) / 127.0;
    level_gain(tone.level) * by_velocity * trim * held
}

/// The fill under a tone's curve for its held level `level_db`: the
/// design's `dbAlpha` on the five light levels — the picked tone Fill to
/// −12 dB and never less than Faint, the others Faint to −24 dB.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn held_fill(level_db: f32, picked: bool) -> Option<Level> {
    match (picked, level_db > -12.0, level_db > -24.0) {
        (true, true, _) => Some(Level::Fill),
        (true, false, _) | (false, _, true) => Some(Level::Faint),
        (false, _, false) => None,
    }
}

/// One tone's curve, as the columns draw it.
#[derive(Clone, Copy, Debug)]
struct Curve {
    look: Look,
    tone: ToneLook,
    response: Response,
    held_hz: f32,
    stroke: Stroke,
    fill: Option<Level>,
    /// Its highest level, dB, and the column there.
    peak: (f32, i32),
    /// Its row at the tag's column.
    tag_y: f32,
}

impl Curve {
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn of(look: Look, ctx: &PictureCtx, velocity: f32) -> Option<Curve> {
        let tone = *ctx.tones.get(look.tone.index())?;
        let held_hz = cutoff_at(&tone, sustain(&tone), velocity);
        let fill = match (look.dark, ctx.sel) {
            (false, ToneSel::One(_)) => {
                held_fill(common::db(held_gain(&tone, velocity)), look.picked)
            }
            (true, _) | (false, ToneSel::All) => None,
        };
        Some(Curve {
            look,
            tone,
            response: Response::of(&tone, held_hz),
            held_hz,
            stroke: look.stroke(),
            fill,
            peak: (-999.0, 0),
            tag_y: 0.0,
        })
    }

    /// Its tag, clear of those `placed`, and over +18 dB its peak's real
    /// level.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn words(
        &self,
        on: &mut dyn Paint,
        band: Plot,
        axes: Axes,
        placed: &mut [Option<common::TagBox>; 4],
    ) {
        let color = self.look.color;
        let tag_x = axes.right - 8_i32;
        common::tone_tag(
            on,
            band,
            (self.look.tone, color),
            (tag_x, self.tag_y - 4.0),
            None,
            placed,
        );
        let (peak_db, peak_x) = self.peak;
        if self.response.mode == FilterMode::Off || !self.look.handles || peak_db <= TOP_DB {
            return;
        }
        let mut words = FmtBuf::new();
        words.write_str(PLUS).ok();
        super::lfo::push_fixed(&mut words, peak_db, 0);
        words.write_str(DB).ok();
        let x = peak_x.clamp(band.left + 20_i32, axes.right - 20_i32);
        box_label(on, words.as_str(), (x, axes.top + 9_i32), true, color);
    }
}

/// The picked tone's cutoffs: held, at the envelope's peak, at velocity
/// 1 and 127, and two octaves up the keys.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Picked {
    color: Rgb565,
    tone: ToneLook,
    held: f32,
    peak: f32,
    soft: f32,
    hard: f32,
    keys: f32,
    marker_x: i32,
}

impl Picked {
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn of(curve: &Curve, velocity: f32, axes: Axes) -> Picked {
        let tone = curve.tone;
        let held = curve.held_hz;
        Picked {
            color: curve.look.color,
            tone,
            held,
            peak: cutoff_at(&tone, 1.0, velocity),
            soft: cutoff_at(&tone, sustain(&tone), 1.0 / 127.0),
            hard: cutoff_at(&tone, sustain(&tone), 1.0),
            keys: held * libm::exp2f(f32::from(tone.tone.filter_key) / 100.0 * 2.0),
            marker_x: px(axes.hz.at(held)),
        }
    }

    /// The dotted ghosts: at the envelope's peak (lit with F.ENV), at
    /// velocity 1 (lit with F.VEL); none where it is the held curve.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn ghosts(self, focus: usize) -> [Option<(Response, Stroke)>; 2] {
        let ghost = |hz: f32, dot: u8, lit: bool, rest: Level| {
            (hz.to_bits() != self.held.to_bits()).then(|| {
                let level = if lit { Level::Full } else { rest };
                (
                    Response::of(&self.tone, hz),
                    Stroke::new(self.color, level).dotted(dot),
                )
            })
        };
        [
            ghost(self.peak, 2, focus == 5, Level::Line),
            ghost(self.soft, 3, focus == 4, Level::Glow),
        ]
    }

    /// The mod marks above the plot, a row each: F.ENV (held → peak),
    /// F.VEL (velocity 1 → 127), KEYF (held → two octaves up); a focused
    /// cell's in the tone's ink.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn marks(self, on: &mut dyn Paint, focus: usize, axes: Axes) {
        let rows = [
            (5_usize, self.held, self.peak),
            (4_usize, self.soft, self.hard),
            (3_usize, self.held, self.keys),
        ];
        let mut y = axes.top - MARKS_H + 1_i32;
        for &(cell, from, to) in &rows {
            let lit = focus == cell;
            let (start, end) = (px(axes.hz.at(from)), px(axes.hz.at(to)));
            let bar = if lit { self.color } else { theme::FAINT };
            on.rect(start.min(end), y, (start - end).abs() + 1_i32, 2, bar);
            let tick = if lit { theme::INK } else { theme::MID };
            on.rect(end, y - 1_i32, 1, 4, tick);
            y += 3_i32;
        }
    }

    /// The cutoff marker: a disc on the held curve, dashed down to the
    /// base as the FilterResponse plot's (2 px every 5); in the tone's
    /// ink while CUTOFF or RESO is focused.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn marker(self, on: &mut dyn Paint, (y, focus): (i32, usize), axes: Axes) {
        let mut dash = y + 6_i32;
        while dash < axes.bottom {
            on.rect(
                self.marker_x,
                dash,
                1,
                2_i32.min(axes.bottom - dash),
                theme::INK,
            );
            dash += 5_i32;
        }
        let color = if matches!(focus, 1 | 2) {
            self.color
        } else {
            theme::INK
        };
        // Held inside the band: no picture draws past it (a clipping
        // `Paint` would put its vtable in bank 1).
        let centre = (
            self.marker_x.clamp(axes.hz.low + 2_i32, axes.right - 2_i32),
            y.min(axes.bottom - 1_i32),
        );
        disc(on, centre, 2, color);
    }
}
