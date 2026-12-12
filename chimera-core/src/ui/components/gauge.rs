// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::band::{GLYPH_GAP, TAPE_GAP};
use super::figures::{braid, cube, rings, staff, tail};
use super::minis::{
    SCOPE_HALF, SCOPE_N, VA_MIX_N, blend_ends, crossfader, feedback_loop, level_bar, scope,
    spirit_level, switch,
};
use crate::ui::draw;
use crate::ui::glyph::{self, Gauge};
use crate::ui::tape_glyph;
use crate::ui::theme;
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

/// Clear air between a large number and its small unit.
pub const UNIT_GAP: i32 = 4;

/// `2.14 kHz` as `("2.14", "kHz")`: a number and its trailing unit (`ms`,
/// `%`, `BT`); a word, or a number with none, is `(text, "")`.
pub fn split_unit(text: &str) -> (&str, &str) {
    let cut = text
        .trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%')
        .len();
    let number = text[..cut].trim_end();
    if cut == text.len() || !number.ends_with(|c: char| c.is_ascii_digit()) {
        return (text, "");
    }
    // A number holds no letters: `A5 dB` is a word.
    if number.chars().any(|c| c.is_ascii_alphabetic()) {
        return (text, "");
    }
    (number, &text[cut..])
}

/// How the band sets a value against its gauge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// The large value, its gauge beside it.
    WithGauge,
    /// The large value alone: it clears the row but not the gauge.
    NoGauge,
    /// The value font, the whole row: past the large value's reach.
    Small,
    /// The value font with VA's MODE scope beside it: a word too wide for
    /// the large numerals there.
    SmallBeside,
}

/// The advance of the large value as `big_value` sets it.
pub fn big_width(value_text: &str) -> i32 {
    let (number, unit) = split_unit(value_text);
    let n = draw::text_width(&theme::FONT_FOCUS, number, 0);
    if unit.is_empty() {
        n
    } else {
        n + UNIT_GAP + draw::text_width(&theme::FONT_VALUE, unit, 0)
    }
}

/// The layout of `value_text` beside `gauge`, in order of fallback: both
/// large, the value alone, the value font. Never overlapping.
pub fn layout(value_text: &str, gauge: &Gauge) -> Layout {
    let w = big_width(value_text);
    // VA's MODE scope and DRUM's icon keep their place for a word the
    // large numerals can't hold
    let beside = |left: i32| {
        let small = draw::text_width(&theme::FONT_VALUE, value_text, theme::LABEL_TRACKING);
        matches!(gauge, Gauge::VaMix(_) | Gauge::Drum(_))
            && theme::MARGIN_X + small + gap(gauge) <= left
    };
    let left = gauge_left(gauge);
    if w > theme::CONTENT_W {
        return match left {
            Some(left) if beside(left) => Layout::SmallBeside,
            _ => Layout::Small,
        };
    }
    match left {
        Some(left) if theme::FOCUS_VALUE_X + w + gap(gauge) > left => {
            if beside(left) {
                Layout::SmallBeside
            } else {
                Layout::NoGauge
            }
        }
        _ => Layout::WithGauge,
    }
}

/// Clear air between the large value and its gauge.
pub const GAUGE_GAP: i32 = 4;

/// The clear air `gauge` keeps from the large value.
fn gap(gauge: &Gauge) -> i32 {
    match gauge {
        Gauge::Tape(_) => TAPE_GAP,
        Gauge::Lfo(_) => GLYPH_GAP,
        _ => GAUGE_GAP,
    }
}

/// The leftmost column `gauge` draws in; `None` for no gauge.
pub fn gauge_left(gauge: &Gauge) -> Option<i32> {
    let end = theme::SCREEN_W - theme::MARGIN_X;
    match gauge {
        Gauge::None => None,
        Gauge::Arc { .. } => Some(theme::ARC_CX - theme::ARC_R - theme::ARC_WIDTH as i32),
        Gauge::Switch { .. } => Some(theme::SWITCH_CX - theme::SWITCH_W / 2),
        Gauge::LevelBar { .. } => Some(theme::LEVEL_TICK_X - 1),
        Gauge::Crossfader { .. } => Some(end - theme::XF_W - theme::XF_CAP_W / 2),
        Gauge::Stability { .. } => Some(end - theme::VIAL_W),
        Gauge::Feedback { .. } => Some(theme::WAVE_X),
        Gauge::Blend { .. } => Some(end - theme::BLEND_W - theme::XF_CAP_W / 2),
        Gauge::Staff { .. } => Some(theme::STAFF_X),
        Gauge::Wave(_) | Gauge::VaWave(_) | Gauge::VaLoop(_) | Gauge::Lfo(_) => Some(theme::WAVE_X),
        Gauge::VaMix(_) => Some(end - theme::VA_MIX_W),
        Gauge::Braid(_) => Some(theme::BRAID_X),
        Gauge::Rings(_) => Some(theme::RINGS_X),
        Gauge::Cube(_) | Gauge::Tail(_) => Some(theme::CUBE_X),
        Gauge::Tape(_) => Some(theme::WAVE_X),
        Gauge::Drum(_) => Some(crate::ui::kit_band::BIG_LEFT),
    }
}

/// A still glyph's reach above and below the arc's centre line, where
/// every one sits: the arc's ring, the tallest.
#[cfg(any(test, feature = "test-support"))]
const GLYPH_HALF_H: i32 = theme::ARC_R + theme::ARC_WIDTH as i32;

/// The box `gauge` takes on the screen, `(x, y, w, h)` by the layout and
/// never the ink, so the editor can centre it and the glyph holds still
/// whatever its value or frame: an animated one's redraw box
/// (`gauge_rect`); a still one from its leftmost column (`gauge_left`) to
/// the right margin it sits flush with (the arc's ring, round its
/// centre, to its own right), `GLYPH_HALF_H` round the centre line.
/// `None`: no gauge. Host only: the editor's module glyphs.
#[cfg(any(test, feature = "test-support"))]
pub fn glyph_box(gauge: &Gauge) -> Option<(i32, i32, i32, i32)> {
    if let Some(rect) = gauge_rect(gauge) {
        return Some(rect);
    }
    let left = gauge_left(gauge)?;
    let right = if let Gauge::Arc { .. } = gauge {
        2 * theme::ARC_CX - left
    } else {
        theme::SCREEN_W - theme::MARGIN_X
    };
    Some((
        left,
        theme::ARC_CY - GLYPH_HALF_H,
        right - left,
        2 * GLYPH_HALF_H,
    ))
}

/// `gauge`, or none where `layout` leaves it out.
pub fn fit_gauge(value_text: &str, gauge: Gauge) -> Gauge {
    match layout(value_text, &gauge) {
        Layout::WithGauge | Layout::SmallBeside => gauge,
        // A TAPE or LFO glyph or the braid stays: its long word drops to
        // the readout size.
        Layout::NoGauge if matches!(gauge, Gauge::Tape(_) | Gauge::Lfo(_) | Gauge::Braid(_)) => {
            gauge
        }
        _ => Gauge::None,
    }
}

/// The box an animated gauge redraws alone each frame; `None` for the
/// still ones.
pub fn gauge_rect(gauge: &Gauge) -> Option<(i32, i32, i32, i32)> {
    match gauge {
        Gauge::Braid(_) => Some((
            theme::BRAID_X,
            theme::BRAID_Y,
            theme::BRAID_W,
            theme::BRAID_H,
        )),
        Gauge::Rings(_) => Some((
            theme::RINGS_X,
            theme::RINGS_Y,
            theme::RINGS_W,
            theme::RINGS_H,
        )),
        Gauge::Cube(_) | Gauge::Tail(_) => {
            Some((theme::CUBE_X, theme::CUBE_Y, theme::CUBE_W, theme::CUBE_H))
        }
        Gauge::Arc { .. }
        | Gauge::None
        | Gauge::Switch { .. }
        | Gauge::LevelBar { .. }
        | Gauge::Crossfader { .. }
        | Gauge::Staff { .. }
        | Gauge::Wave(_)
        | Gauge::VaWave(_)
        | Gauge::VaLoop(_)
        | Gauge::VaMix(_)
        | Gauge::Blend { .. }
        | Gauge::Tape(_)
        | Gauge::Lfo(_)
        | Gauge::Stability { .. }
        | Gauge::Feedback { .. }
        | Gauge::Drum(_) => None,
    }
}

/// `gauge` alone, at the focus band's right, beside a hint at `size`.
pub fn draw_gauge<D>(d: &mut D, gauge: Gauge, size: theme::TextSize)
where
    D: DrawTarget<Color = Rgb565>,
{
    match gauge {
        Gauge::None => {}
        Gauge::Braid(b) => braid(d, &b),
        Gauge::Rings(r) => rings(d, &r),
        Gauge::Cube(c) => cube(d, &c),
        Gauge::Tail(t) => tail(d, &t),
        Gauge::Switch { on } => switch(d, on),
        Gauge::LevelBar { value, ticks } => level_bar(d, value, ticks, size),
        Gauge::Crossfader { value } => crossfader(d, value, theme::XF_W),
        Gauge::Staff { step, accidental } => staff(d, step, accidental),
        Gauge::Wave(k) => scope(d, &glyph::kind_trace::<SCOPE_N>(k, SCOPE_HALF)),
        Gauge::VaWave(m) => scope(d, &glyph::va_wave_trace::<SCOPE_N>(m, SCOPE_HALF)),
        Gauge::VaLoop(b0) => scope(d, &glyph::va_loop_trace::<SCOPE_N>(b0, SCOPE_HALF)),
        Gauge::VaMix(v) => scope(d, &glyph::va_mix_trace::<VA_MIX_N>(&v, SCOPE_HALF)),
        Gauge::Blend { value, mode } => {
            crossfader(d, value, theme::BLEND_W);
            blend_ends(d, glyph::blend_ends(mode));
        }
        Gauge::Tape(t) => tape_glyph::draw(d, &t, &tape_glyph::Palette::THEME),
        Gauge::Lfo(g) => crate::ui::lfo_glyph::draw(d, &g),
        Gauge::Stability { offset, reach } => spirit_level(d, offset.into(), reach.into()),
        Gauge::Feedback { q } => feedback_loop(d, q.into()),
        Gauge::Drum(m) => crate::ui::kit_band::big_icon(d, m),
        Gauge::Arc { value, bipolar } => draw::arc_gauge(
            d,
            theme::ARC_CX,
            theme::ARC_CY,
            theme::ARC_R,
            theme::ARC_WIDTH,
            value,
            bipolar,
            theme::FAINT,
            theme::ACCENT,
        ),
    }
}
