// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Direction A drawing primitives (ADR 0016): text in the u8g2 faces, thin
//! bars, arc gauges, pills, dots and rings. No outline boxes but the matrix
//! grid's (ADR 0041). Every function ignores draw errors (the targets are
//! infallible framebuffers).

use crate::dsp::clampf;
use crate::ui::theme;
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::geometry::{AngleUnit, Point, Size};
use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::primitives::{
    Arc, Circle, CornerRadii, Line, PrimitiveStyle, Rectangle, RoundedRectangle, StyledDrawable,
};
use u8g2_fonts::FontRenderer;
use u8g2_fonts::types::{FontColor, VerticalPosition};

/// Draw `s` with its baseline at `y`; returns the advance in pixels.
pub fn text<D>(d: &mut D, font: &FontRenderer, s: &str, x: i32, y: i32, color: Rgb565) -> i32
where
    D: DrawTarget<Color = Rgb565>,
{
    font.render(
        s,
        Point::new(x, y),
        VerticalPosition::Baseline,
        FontColor::Transparent(color),
        d,
    )
    .map_or(0, |dims| dims.advance.x)
}

/// Draw `s` with `tracking` extra pixels after each glyph; returns the advance.
pub fn text_tracked<D>(
    d: &mut D,
    font: &FontRenderer,
    s: &str,
    x: i32,
    y: i32,
    color: Rgb565,
    tracking: i32,
) -> i32
where
    D: DrawTarget<Color = Rgb565>,
{
    let mut cx = x;
    for ch in s.chars() {
        if let Some(adv) = mark_adv(ch) {
            draw_mark(d, ch, cx, y, color);
            cx += adv + tracking;
            continue;
        }
        let adv = font
            .render(
                ch,
                Point::new(cx, y),
                VerticalPosition::Baseline,
                FontColor::Transparent(color),
                d,
            )
            .map_or(0, |dims| dims.advance.x);
        cx += adv + tracking;
    }
    cx - x
}

/// Marks: characters the ASCII u8g2 faces lack, drawn as primitives by
/// `text_tracked` and counted by `text_width`. `·` is a 2×2 dot.
pub const MIDDOT: char = '·';
/// A 3×5 chevron: a row that opens more.
pub const CHEVRON: char = '›';
/// Its mirror: a row that opens the page before.
pub const CHEVRON_LEFT: char = '‹';
/// A filled dot, r = 2: the loaded one.
pub const BULLET: char = '●';
/// A hollow dot, r = 2.
pub const RING: char = '◦';
/// 3×5 triangles, a turn's way: `◂▸` along a row, `▴▾` up and down.
pub const LEFT: char = '◂';
pub const RIGHT: char = '▸';
pub const UP: char = '▴';
pub const DOWN: char = '▾';
/// A 6×5 arrow: a CC to the cell it drives.
pub const ARROW: char = '→';
/// Three 1 px dots on the baseline: a LARGE list word cut short (ADR 0154).
pub const ELLIPSIS: char = '…';

fn mark_adv(ch: char) -> Option<i32> {
    match ch {
        MIDDOT => Some(3),
        CHEVRON | CHEVRON_LEFT => Some(5),
        BULLET | RING => Some(6),
        LEFT | RIGHT => Some(4),
        UP | DOWN => Some(5),
        ARROW if cfg!(feature = "midi-map") => Some(7),
        ELLIPSIS => Some(6),
        _ => None,
    }
}

#[inline(never)]
fn draw_mark<D>(d: &mut D, ch: char, x: i32, y: i32, color: Rgb565)
where
    D: DrawTarget<Color = Rgb565>,
{
    match ch {
        MIDDOT => fill_rect(d, x, y - 4, 2, 2, color),
        CHEVRON => {
            line(d, x, y - 6, x + 2, y - 4, color, 1);
            line(d, x + 2, y - 4, x, y - 2, color, 1);
        }
        CHEVRON_LEFT => {
            line(d, x + 2, y - 6, x, y - 4, color, 1);
            line(d, x, y - 4, x + 2, y - 2, color, 1);
        }
        BULLET => dot(d, x + 2, y - 4, 2, color),
        ARROW if cfg!(feature = "midi-map") => {
            fill_rect(d, x, y - 4, 6, 1, color);
            line(d, x + 3, y - 6, x + 5, y - 4, color, 1);
            line(d, x + 5, y - 4, x + 3, y - 2, color, 1);
        }
        RING => ring(d, x + 2, y - 4, 2, color, 1),
        ELLIPSIS => {
            for i in 0..3 {
                fill_rect(d, x + 2 * i, y - 1, 1, 1, color);
            }
        }
        LEFT | RIGHT | UP | DOWN => {
            for i in 0..3 {
                let (x, y, w, h) = match ch {
                    RIGHT => (x + i, y - 6 + i, 1, 5 - 2 * i),
                    LEFT => (x + 2 - i, y - 6 + i, 1, 5 - 2 * i),
                    UP => (x + i, y - 3 - i, 5 - 2 * i, 1),
                    _ => (x + i, y - 5 + i, 5 - 2 * i, 1),
                };
                fill_rect(d, x, y, w, h, color);
            }
        }
        _ => debug_assert!(false, "{ch:?} is not a mark"),
    }
}

/// Advance of `s` in `font` (with `tracking` after each glyph).
pub fn text_width(font: &FontRenderer, s: &str, tracking: i32) -> i32 {
    let adv = font
        .get_rendered_dimensions(s, Point::zero(), VerticalPosition::Baseline)
        .map_or(0, |dims| dims.advance.x);
    let marks: i32 = s.chars().filter_map(mark_adv).sum();
    adv + marks + tracking * s.chars().count() as i32
}

/// The first of `fonts` (largest first) that sets `s` within `w`.
pub fn fit_font<'a>(fonts: &[&'a FontRenderer], s: &str, w: i32) -> Option<&'a FontRenderer> {
    fonts.iter().copied().find(|f| text_width(f, s, 0) <= w)
}

/// A box a fitted text must stay inside: x `left..right`, y `top..bottom`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// `s` in `face` from `x` on baseline `y`: at `size` where it fits before
/// `slot.right`, else NORMAL (`theme::fit`). Returns the advance.
#[expect(
    clippy::too_many_arguments,
    reason = "a draw call: the target, the place, the size and the style, as the other draw helpers take them"
)]
pub fn text_fit<D>(
    d: &mut D,
    face: theme::Face,
    size: theme::TextSize,
    s: &str,
    x: i32,
    y: i32,
    color: Rgb565,
    tracking: i32,
    slot: Slot,
) -> i32
where
    D: DrawTarget<Color = Rgb565>,
{
    let size = theme::fit(size, slot.right - x, |z| {
        text_width(theme::font(face, z), s, tracking)
    });
    let font = theme::font(face, size);
    // NORMAL is the layout as drawn and locked; only LARGE is checked.
    #[cfg(feature = "test-support")]
    if size == theme::TextSize::Large {
        overflow::check(font, s, x, y, tracking, slot);
    }
    text_tracked(d, font, s, x, y, color, tracking)
}

/// `s` from `x` in `font`, whole if it fits before `slot.right`, else its
/// longest start that leaves room for `ELLIPSIS`, then the ellipsis: one
/// LARGE face for a whole list column (ADR 0154). Returns the advance.
#[expect(
    clippy::too_many_arguments,
    reason = "a draw call: the target, the place, the size and the style, as the other draw helpers take them"
)]
pub fn text_cut<D>(
    d: &mut D,
    font: &FontRenderer,
    s: &str,
    x: i32,
    y: i32,
    color: Rgb565,
    tracking: i32,
    slot: Slot,
) -> i32
where
    D: DrawTarget<Color = Rgb565>,
{
    let w = slot.right - x;
    let dots = mark_adv(ELLIPSIS).unwrap_or(0) + tracking;
    let end = if text_width(font, s, tracking) <= w {
        s.len()
    } else {
        let mut end = s.len();
        while end > 0 && text_width(font, &s[..end], tracking) + dots > w {
            end -= 1;
            while !s.is_char_boundary(end) {
                end -= 1;
            }
        }
        end
    };
    let head = if end == s.len() {
        s
    } else {
        s[..end].trim_end()
    };
    #[cfg(feature = "test-support")]
    overflow::check(font, head, x, y, tracking, slot);
    let adv = text_tracked(d, font, head, x, y, color, tracking);
    if end == s.len() {
        return adv;
    }
    draw_mark(d, ELLIPSIS, x + adv, y, color);
    adv + dots
}

/// Every fitted text's inked box against its slot, per thread: the
/// LARGE walk's no-overflow check (ADR 0154).
#[cfg(feature = "test-support")]
pub mod overflow {
    extern crate std;
    use super::{Slot, text_width};
    use core::cell::RefCell;
    use embedded_graphics::geometry::Point;
    use std::string::String;
    use std::vec::Vec;
    use u8g2_fonts::FontRenderer;
    use u8g2_fonts::types::VerticalPosition;

    std::thread_local! {
        static SPILLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn check(font: &FontRenderer, s: &str, x: i32, y: i32, t: i32, slot: Slot) {
        let Ok(dims) =
            font.get_rendered_dimensions(s, Point::new(x, y), VerticalPosition::Baseline)
        else {
            return;
        };
        let Some(bb) = dims.bounding_box else {
            return;
        };
        // The advance less the last glyph's tracking: the tracked run's ink.
        let right = x + text_width(font, s, t) - t;
        let (top, bottom) = (bb.top_left.y, bb.top_left.y + bb.size.height as i32);
        if x < slot.left || right > slot.right || top < slot.top || bottom > slot.bottom {
            SPILLS.with(|v| {
                let mut v = v.borrow_mut();
                // Held to 64: a suite that never takes them stays small.
                if v.len() < 64 {
                    v.push(std::format!(
                        "{s:?} inks x {x}..{right} y {top}..{bottom}, slot {slot:?}"
                    ));
                }
            });
        }
    }

    /// The spills since the last call, cleared.
    pub fn take() -> Vec<String> {
        SPILLS.with(|v| core::mem::take(&mut *v.borrow_mut()))
    }
}

/// Draw `s` ending at `right` (exclusive).
pub fn text_right<D>(
    d: &mut D,
    font: &FontRenderer,
    s: &str,
    right: i32,
    y: i32,
    color: Rgb565,
    tracking: i32,
) where
    D: DrawTarget<Color = Rgb565>,
{
    let w = text_width(font, s, tracking);
    text_tracked(d, font, s, right - w, y, color, tracking);
}

/// Draw `s` centred on `cx`.
pub fn text_center<D>(
    d: &mut D,
    font: &FontRenderer,
    s: &str,
    cx: i32,
    y: i32,
    color: Rgb565,
    tracking: i32,
) where
    D: DrawTarget<Color = Rgb565>,
{
    let w = text_width(font, s, tracking);
    text_tracked(d, font, s, cx - w / 2, y, color, tracking);
}

pub fn fill_rect<D>(d: &mut D, x: i32, y: i32, w: i32, h: i32, color: Rgb565)
where
    D: DrawTarget<Color = Rgb565>,
{
    if w > 0 && h > 0 {
        let _ = Rectangle::new(Point::new(x, y), Size::new(w as u32, h as u32))
            .draw_styled(&PrimitiveStyle::with_fill(color), d);
    }
}

pub fn line<D>(d: &mut D, x0: i32, y0: i32, x1: i32, y1: i32, color: Rgb565, width: u32)
where
    D: DrawTarget<Color = Rgb565>,
{
    let _ = Line::new(Point::new(x0, y0), Point::new(x1, y1))
        .draw_styled(&PrimitiveStyle::with_stroke(color, width), d);
}

/// A viz accent line: the spec's 1.5-px line rounded up to 2 px, since the
/// display has no anti-aliasing. Two adjacent 1-px strokes, the second one
/// row below, so the extra pixel stays inside the band under the curve.
pub fn thick_line<D>(d: &mut D, x0: i32, y0: i32, x1: i32, y1: i32, color: Rgb565)
where
    D: DrawTarget<Color = Rgb565>,
{
    line(d, x0, y0, x1, y1, color, 1);
    line(d, x0, y0 + 1, x1, y1 + 1, color, 1);
}

/// Filled circle of radius `r` centred on (cx, cy). A negative `r` draws
/// nothing (rather than clamping to 0, which would still draw a 1px dot).
pub fn dot<D>(d: &mut D, cx: i32, cy: i32, r: i32, color: Rgb565)
where
    D: DrawTarget<Color = Rgb565>,
{
    if r < 0 {
        return;
    }
    let _ = Circle::with_center(Point::new(cx, cy), (2 * r + 1) as u32)
        .draw_styled(&PrimitiveStyle::with_fill(color), d);
}

/// Circle outline of radius `r`. A negative `r` draws nothing.
pub fn ring<D>(d: &mut D, cx: i32, cy: i32, r: i32, color: Rgb565, width: u32)
where
    D: DrawTarget<Color = Rgb565>,
{
    if r < 0 {
        return;
    }
    let _ = Circle::with_center(Point::new(cx, cy), (2 * r + 1) as u32)
        .draw_styled(&PrimitiveStyle::with_stroke(color, width), d);
}

/// An impossible patch (a tap row's X cell): a 5 × 5 X of two 1 px
/// diagonals in MID, centred on (cx, cy). Not a dash, not a dimmed cell.
pub fn x_mark<D>(d: &mut D, cx: i32, cy: i32)
where
    D: DrawTarget<Color = Rgb565>,
{
    line(d, cx - 2, cy - 2, cx + 2, cy + 2, theme::MID, 1);
    line(d, cx - 2, cy + 2, cx + 2, cy - 2, theme::MID, 1);
}

/// The filter LEVEL's clip LED: a 3 px ALERT ring, filled to a radius of
/// `fill` (0..=1) of it; at 1 it is solid.
pub fn clip_led<D>(d: &mut D, cx: i32, cy: i32, fill: f32)
where
    D: DrawTarget<Color = Rgb565>,
{
    ring(d, cx, cy, 3, theme::ALERT, 1);
    dot(
        d,
        cx,
        cy,
        libm::roundf(clampf(fill, 0.0, 1.0) * 3.0) as i32 - 1,
        theme::ALERT,
    );
}

/// Filled rounded rectangle with fully round ends (radius h/2). A
/// non-positive `w` or `h` draws nothing, the same guard `fill_rect` uses —
/// otherwise `w`/`h` (and the radius derived from `h`) would cast a
/// negative value to a huge `u32`.
pub fn pill<D>(d: &mut D, x: i32, y: i32, w: i32, h: i32, color: Rgb565)
where
    D: DrawTarget<Color = Rgb565>,
{
    if w <= 0 || h <= 0 {
        return;
    }
    let r = (h / 2) as u32;
    let _ = RoundedRectangle::new(
        Rectangle::new(Point::new(x, y), Size::new(w as u32, h as u32)),
        CornerRadii::new(Size::new(r, r)),
    )
    .draw_styled(&PrimitiveStyle::with_fill(color), d);
}

/// Filled rounded rectangle with corner `radius`; nothing for a
/// non-positive `w` or `h`.
pub fn round_rect<D>(d: &mut D, x: i32, y: i32, w: i32, h: i32, radius: u32, color: Rgb565)
where
    D: DrawTarget<Color = Rgb565>,
{
    if w <= 0 || h <= 0 {
        return;
    }
    let _ = RoundedRectangle::new(
        Rectangle::new(Point::new(x, y), Size::new(w as u32, h as u32)),
        CornerRadii::new(Size::new(radius, radius)),
    )
    .draw_styled(&PrimitiveStyle::with_fill(color), d);
}

/// Rounded-rectangle outline (the matrix cursor).
pub fn round_outline<D>(d: &mut D, x: i32, y: i32, w: i32, h: i32, radius: u32, color: Rgb565)
where
    D: DrawTarget<Color = Rgb565>,
{
    if w <= 0 || h <= 0 {
        return;
    }
    let _ = RoundedRectangle::new(
        Rectangle::new(Point::new(x, y), Size::new(w as u32, h as u32)),
        CornerRadii::new(Size::new(radius, radius)),
    )
    .draw_styled(&PrimitiveStyle::with_stroke(color, 1), d);
}

/// Thin value bar: `track` over `w`, then the value in `fill`. Unipolar bars
/// grow from the left; bipolar bars grow from the centre. `value` is 0..1
/// (bipolar centre 0.5). The fill is at least 2 px so zero stays visible.
#[expect(
    clippy::too_many_arguments,
    reason = "a draw call: the target, the place, the size and the style, as the other draw helpers take them"
)]
pub fn bar<D>(
    d: &mut D,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    value: f32,
    bipolar: bool,
    track: Rgb565,
    fill: Rgb565,
) where
    D: DrawTarget<Color = Rgb565>,
{
    fill_rect(d, x, y, w, h, track);
    let v = clampf(value, 0.0, 1.0);
    if bipolar {
        let c = x + w / 2;
        let len = ((v - 0.5) * w as f32) as i32;
        let (x0, x1) = if len >= 0 { (c, c + len) } else { (c + len, c) };
        let x1 = x1.max(x0 + 2);
        fill_rect(d, x0, y, x1 - x0, h, fill);
    } else {
        let len = ((v * w as f32 + 0.5) as i32).max(2);
        fill_rect(d, x, y, len, h, fill);
    }
}

/// An arc of radius `r`, `width` wide, from `start` degrees (0 at 3:00,
/// clockwise) through `sweep` degrees.
#[expect(
    clippy::too_many_arguments,
    reason = "a draw call: the target, the place, the size and the style, as the other draw helpers take them"
)]
pub fn arc<D>(
    d: &mut D,
    cx: i32,
    cy: i32,
    r: i32,
    width: u32,
    start: f32,
    sweep: f32,
    color: Rgb565,
) where
    D: DrawTarget<Color = Rgb565>,
{
    let _ = Arc::with_center(
        Point::new(cx, cy),
        (2 * r + 1) as u32,
        start.deg(),
        sweep.deg(),
    )
    .draw_styled(&PrimitiveStyle::with_stroke(color, width), d);
}

/// 270° gauge from 7:30 clockwise to 4:30 (the mockup's 0.75π..2.25π).
/// Track in `track`; the value arc in `fill` from the start (unipolar) or
/// from 12:00 (bipolar). Round caps.
#[expect(
    clippy::too_many_arguments,
    reason = "a draw call: the target, the place, the size and the style, as the other draw helpers take them"
)]
pub fn arc_gauge<D>(
    d: &mut D,
    cx: i32,
    cy: i32,
    r: i32,
    width: u32,
    value: f32,
    bipolar: bool,
    track: Rgb565,
    fill: Rgb565,
) where
    D: DrawTarget<Color = Rgb565>,
{
    const START: f32 = 135.0;
    const SWEEP: f32 = 270.0;
    let v = clampf(value, 0.0, 1.0);
    arc(d, cx, cy, r, width, START, SWEEP, track);
    let end = START + SWEEP * v;
    let (from, to) = if bipolar {
        let mid = START + SWEEP / 2.0;
        if end >= mid { (mid, end) } else { (end, mid) }
    } else {
        (START, end.max(START + 1.0))
    };
    // A bipolar zero sweeps nothing: an empty arc would draw a stray tick
    // at 6:00, in the focus hint's row. The caps mark it.
    if to > from {
        arc(d, cx, cy, r, width, from, to - from, fill);
    }
    let cap = (width as i32) / 2;
    for a in [from, to] {
        let (px, py) = polar(cx, cy, r as f32, (a + 90.0) / 360.0);
        dot(d, px, py, cap, fill);
    }
}

/// The point `turn` (clockwise from 12:00, any range) round (`cx`, `cy`),
/// `r` out, by the DSP's sine table rather than libm.
pub fn polar(cx: i32, cy: i32, r: f32, turn: f32) -> (i32, i32) {
    use crate::dsp::fast_sin_turns as sin;
    (
        cx + libm::roundf(r * sin(turn)) as i32,
        cy - libm::roundf(r * sin(turn + 0.25)) as i32,
    )
}

/// A right arrow ("→") at the text baseline in the label size; returns its width.
pub fn arrow<D>(d: &mut D, x: i32, y: i32, color: Rgb565) -> i32
where
    D: DrawTarget<Color = Rgb565>,
{
    let my = y - 3;
    line(d, x, my, x + 7, my, color, 1);
    line(d, x + 5, my - 2, x + 7, my, color, 1);
    line(d, x + 5, my + 2, x + 7, my, color, 1);
    8
}
