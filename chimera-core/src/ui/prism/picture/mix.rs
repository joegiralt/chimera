// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! HOME's MIX (TONE, WAVE or LEVEL focused): the JD-800 palette as a
//! picture. Each tone a column: its letter, one period of its wave, the
//! wave's name and its role (STRIKE or LOOP), and a fader at its LEVEL on
//! one dB scale shared by all four; beside them ALL, the tones that play
//! C4 summed. On ALL every fader is an outline: the palette itself.

use embedded_graphics::pixelcolor::Rgb565;

use super::amp::{ALL, OFF, in_range};
use super::common::{
    DB_RANGE, DbAxis, Level, Look, db, fx, label_width, letter, level_gain, lit, looks,
    push_number, px,
};
use super::home::{DB, Role};
use super::wave::{Shape, sounding_hz};
use super::{PictureCtx, Plot, ToneLook};
use crate::addr::Tone;
use crate::dsp::clampf;
use crate::ui::fmt::FmtBuf;
use crate::ui::prism::ToneSel;
use crate::ui::tape_strip::Paint;
use crate::ui::theme;

/// MIX's cell in focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Focus {
    Tone,
    Wave,
    Level,
}

/// A column's left from the band's, the pitch between columns and a
/// column's width: four tones, then ALL's narrower one to the band's
/// right. The widest words (`GLASS`, `STRIKE`) fit a pitch.
const FIRST: i32 = 24;
const PITCH: i32 = 42;
const WIDTH: i32 = 36;
/// The dB scale's step between numbered lines.
const STEP_DB: i32 = 12;
/// A fader's width, centred in its column.
const FADER: i32 = 12;
/// The wave's half height, px, about its column's scope row.
const SWING: f32 = 10.0;

/// MIX's rows, from the band's top: the letters' baseline, the scope's
/// top, middle and bottom, the wave's and role's baselines, and the dB
/// scale's top (0 dB); the scale's base (−48 dB) and the numbers'
/// baseline from its bottom.
struct Rows {
    letter: i32,
    scope: (i32, i32, i32),
    wave: i32,
    role: i32,
    axis: DbAxis,
    number: i32,
}

impl Rows {
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn of(band: Plot) -> Rows {
        let top = band.top;
        Rows {
            letter: top + 8_i32,
            scope: (top + 11_i32, top + 22_i32, top + 33_i32),
            wave: top + 44_i32,
            role: top + 53_i32,
            axis: DbAxis {
                top: top + 60_i32,
                base: band.bottom() - 13_i32,
                range: DB_RANGE,
            },
            number: band.bottom() - 2_i32,
        }
    }
}

/// MIX's picture of `ctx` in `band`, onto `on`, `focus` in focus.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub(super) fn draw(on: &mut dyn Paint, band: Plot, ctx: &PictureCtx, focus: Focus) {
    let rows = Rows::of(band);
    scale(on, band, &rows);
    let shown = looks(ctx.sel, ctx.tones.map(|tone| tone.on));
    let mut power = 0.0_f32;
    for (id, (tone, at)) in Tone::ALL.into_iter().zip(ctx.tones.iter().zip(0_i32..)) {
        let left = band.left + FIRST + PITCH * at;
        let look = shown.iter().flatten().find(|look| look.tone == id);
        // Off: its letter, and OFF where its wave would be.
        let Some(look) = look.filter(|look| !look.dark) else {
            column_off(on, left, &rows, letter(id));
            continue;
        };
        let gain = level_gain(tone.tone.level);
        if in_range(&tone.tone, ctx.reference.note) {
            power += gain * gain;
        }
        column(on, (left, &rows), (look, tone), (ctx.sel, focus));
    }
    sum(on, band, &rows, libm::sqrtf(power));
}

/// The dB scale: its depths numbered at the band's left, a dotted line
/// across the columns at each, and DB over the numbers.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn scale(on: &mut dyn Paint, band: Plot, rows: &Rows) {
    on.label(DB, band.left, rows.role, theme::MID);
    let mut depth = 0_i32;
    while depth <= px(DB_RANGE) {
        let y = px(rows.axis.y(-fx(depth)));
        let mut words = FmtBuf::new();
        push_number(&mut words, -depth);
        let width = label_width(words.as_str());
        on.label(
            words.as_str(),
            band.left + FIRST - 4_i32 - width,
            y + 3_i32,
            theme::MID,
        );
        let mut x = band.left + FIRST;
        while x < band.right() {
            on.rect(x, y, 1, 1, theme::FAINT);
            x += 3_i32;
        }
        depth += STEP_DB;
    }
}

/// A column for a tone that is off: its letter in MID, a dotted box
/// where its wave would be, OFF in it, and no fader.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn column_off(on: &mut dyn Paint, left: i32, rows: &Rows, name: &str) {
    let centre = left + WIDTH / 2_i32;
    centred(on, name, (centre, rows.letter), theme::MID);
    let (top, _, bottom) = rows.scope;
    let mut x = left;
    while x < left + WIDTH {
        on.rect(x, top, 1, 1, theme::MID);
        on.rect(x, bottom, 1, 1, theme::MID);
        x += 2_i32;
    }
    let mut y = top;
    while y <= bottom {
        on.rect(left, y, 1, 1, theme::MID);
        on.rect(left + WIDTH - 1_i32, y, 1, 1, theme::MID);
        y += 2_i32;
    }
    centred(
        on,
        OFF,
        (centre, (top + bottom) / 2_i32 + 4_i32),
        theme::MID,
    );
}

/// Tone `look`'s column from `left`: its letter, wave, words and fader,
/// lit as the selection and `focus` ask.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn column(
    on: &mut dyn Paint,
    (left, rows): (i32, &Rows),
    (look, tone): (&Look, &ToneLook),
    (sel, focus): (ToneSel, Focus),
) {
    let centre = left + WIDTH / 2_i32;
    let ink = look.color;
    let (letter_ink, line) = if look.picked {
        (ink, Level::Full)
    } else {
        (lit(ink, Level::Line), Level::Line)
    };
    if look.picked {
        let (top, _, bottom) = rows.scope;
        on.rect(
            left,
            top,
            WIDTH,
            bottom - top + 1_i32,
            lit(ink, Level::Faint),
        );
    }
    centred(on, letter(look.tone), (centre, rows.letter), letter_ink);
    scope(on, (left, rows.scope.1), tone, lit(ink, line));
    let wave_ink = match (look.picked, focus) {
        (true, Focus::Wave) => ink,
        (true, Focus::Tone | Focus::Level) => theme::INK2,
        (false, _) => theme::MID,
    };
    centred(on, tone.tone.wave.ident(), (centre, rows.wave), wave_ink);
    let role_ink = if look.picked { theme::INK2 } else { theme::MID };
    let role = Role::of(tone.tone.wave);
    centred(on, role.word(), (centre, rows.role), role_ink);
    let fader = Fader {
        x: centre - FADER / 2_i32,
        level_db: db(level_gain(tone.tone.level)),
    };
    let lit_level = look.picked && focus == Focus::Level;
    let paint = match (sel, look.picked) {
        (ToneSel::All, _) => Bar::Outline(ink),
        (ToneSel::One(_), true) => Bar::Solid(ink),
        (ToneSel::One(_), false) => Bar::Solid(lit(ink, Level::Line)),
    };
    fader.draw(on, rows, paint, lit_level);
    let number_ink = if lit_level { ink } else { theme::MID };
    fader.number(on, (centre, rows.number), number_ink);
}

/// A fader's bar: filled, or (on ALL) an outline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bar {
    Solid(Rgb565),
    Outline(Rgb565),
}

/// A fader: its left and its level, dB.
struct Fader {
    x: i32,
    level_db: f32,
}

impl Fader {
    /// The track, and the bar from the base up to the level when it is
    /// on the scale; `lit`, a white cap on it.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn draw(&self, on: &mut dyn Paint, rows: &Rows, paint: Bar, lit: bool) {
        let axis = rows.axis;
        on.rect(
            self.x,
            axis.top,
            FADER,
            axis.base - axis.top + 1_i32,
            theme::FAINT,
        );
        if self.level_db <= -axis.range {
            return;
        }
        let top = px(axis.y(self.level_db));
        let height = axis.base - top + 1_i32;
        match paint {
            Bar::Solid(color) => on.rect(self.x, top, FADER, height, color),
            Bar::Outline(color) => {
                on.rect(self.x, top, FADER, 1, color);
                on.rect(self.x, axis.base, FADER, 1, color);
                on.rect(self.x, top, 1, height, color);
                on.rect(self.x + FADER - 1_i32, top, 1, height, color);
            }
        }
        if lit {
            on.rect(self.x, top, FADER, 2, theme::INK);
        }
    }

    /// The level in whole dB under the fader, centred on `x` at `y`; none
    /// off the scale.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn number(&self, on: &mut dyn Paint, (x, y): (i32, i32), color: Rgb565) {
        if self.level_db <= -DB_RANGE {
            return;
        }
        let mut words = FmtBuf::new();
        push_number(&mut words, px(self.level_db));
        centred(on, words.as_str(), (x, y), color);
    }
}

/// ALL's column: the tones that play C4, summed as power, a white bar
/// on the same scale.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn sum(on: &mut dyn Paint, band: Plot, rows: &Rows, gain: f32) {
    let left = band.left + FIRST + PITCH * 4_i32;
    let centre = (left + band.right()) / 2_i32;
    centred(on, ALL, (centre, rows.letter), theme::INK);
    let fader = Fader {
        x: centre - FADER / 2_i32,
        level_db: db(gain),
    };
    fader.draw(on, rows, Bar::Solid(theme::INK2), false);
    fader.number(on, (centre, rows.number), theme::INK2);
}

/// One period of `tone`'s wave from `left`, `WIDTH` wide, about row
/// `mid`, each column joined to the last.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn scope(on: &mut dyn Paint, (left, mid): (i32, i32), tone: &ToneLook, color: Rgb565) {
    let hz = sounding_hz(tone, 0.0);
    let shape = Shape::of(tone.tone.wave.source(), hz);
    let span = fx(WIDTH - 2_i32);
    let mut last: Option<i32> = None;
    for step in 0_i32..WIDTH - 1_i32 {
        let seconds = fx(step) / span / hz;
        let value = clampf(shape.at(hz, seconds), -1.0, 1.0);
        let y = mid - px(value * SWING);
        let (from, to) = last.map_or((y, y), |was| (was.min(y), was.max(y)));
        on.rect(left + 1_i32 + step, from, 1, to - from + 1_i32, color);
        last = Some(y);
    }
}

/// `text` centred on `x`, its baseline `y`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn centred(on: &mut dyn Paint, text: &str, (x, y): (i32, i32), color: Rgb565) {
    on.label(text, x - label_width(text) / 2_i32, y, color);
}
