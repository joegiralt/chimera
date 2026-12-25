// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! HOME's picture (the glyph design's `G['HOME']`): the tones in time on
//! a dB axis, C4 at velocity 100, each dotted again at the soft hit; in
//! white, dotted and tagged ALL, the layered note they make. Under them
//! each tone's keys, LOW to HIGH, with C4 marked (a keyboard while LOW or
//! HIGH is focused), and at the end each tone's pan.

use core::fmt::Write;

use embedded_graphics::pixelcolor::Rgb565;

use super::amp::{
    ALL, AmpEnv, DbLine, Dot, Envelope, LEFT, RIGHT, SPACE, TONE, TONES, Tail, alpha, boxed,
    clipped, disc, dotted, edited, fill, in_range, lit_color, note_off_line, shade, tone_gain,
    window,
};
use super::common::{
    Column, DB_RANGE, DbAxis, Level, Look, TagBox, TimeAxis, Zoom, add, chevron, db,
    db_numbers_left, db_ticks, fx, label_width, looks, push_number, px, scale_bar, stacked_tag,
};
use super::{PictureCtx, Plot, ToneLook};
use crate::ui::fmt::FmtBuf;
use crate::ui::prism::ToneSel;
use crate::ui::saver::note_name;
use crate::ui::tape_strip::Paint;
use crate::ui::theme;

/// The first row below a tall page's status line: its hint (`MIX + -/+
/// TONE · …`) is drawn over the band's top left, y 28–42.
const BELOW_HINT: i32 = 43;

/// The part of `band` a picture draws in: a tall band below the status
/// line's hint, so the hint reads clean.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn body(band: Plot) -> Plot {
    if band.tall() && band.top < BELOW_HINT {
        Plot {
            top: BELOW_HINT,
            height: band.bottom() - BELOW_HINT,
            ..band
        }
    } else {
        band
    }
}

/// HOME's cells, in knob order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cell {
    Tone,
    Wave,
    Level,
    Low,
    High,
    Pan,
}

impl Cell {
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn of(focus: usize) -> Cell {
        match focus {
            1 => Cell::Wave,
            2 => Cell::Level,
            3 => Cell::Low,
            4 => Cell::High,
            5 => Cell::Pan,
            _ => Cell::Tone,
        }
    }

    /// LOW or HIGH: the keys drawn as a keyboard.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn keys(self) -> bool {
        matches!(self, Cell::Low | Cell::High)
    }
}

/// HOME's window, kept between frames for its hysteresis.
static ZOOM: Zoom = Zoom::new();

/// One tone on HOME, a column at a time.
struct Layer {
    look: Look,
    tone: ToneLook,
    env: AmpEnv,
    /// Playing at C4: a tone out of range is a dotted ray, left out of
    /// the sum.
    live: bool,
    /// Its gains at velocity 100 and at the soft hit.
    gain: f32,
    soft_gain: f32,
    main: DbLine,
    soft: DbLine,
    tail: Tail,
    edge: Option<f32>,
    /// The highest row the curve reaches, for LEVEL's dot.
    peak: Option<(i32, f32)>,
}

/// The layered note: every live tone's light summed as power.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn total(layers: &[Option<Layer>; 4], note_off: f32, seconds: f32, soft: bool) -> f32 {
    let power = layers
        .iter()
        .flatten()
        .filter(|layer| layer.live)
        .map(|layer| {
            let gain = if soft { layer.soft_gain } else { layer.gain };
            let level = gain * layer.env.at(note_off, seconds);
            level * level
        })
        .sum::<f32>();
    libm::sqrtf(power)
}

/// HOME's picture of `ctx` in `band`, onto `on`.
/// Out of line, in its own section: inlined into `band`'s caller, the
/// machine outliner would share its calls from bank 1 (ADR 0175).
#[inline(never)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn draw(on: &mut dyn Paint, band: Plot, ctx: &PictureCtx, _anim: &[f32; 6]) {
    let band = body(band);
    let cell = Cell::of(ctx.focus);
    let note = ctx.reference;
    let strip = if cell.keys() { 17_i32 } else { 9_i32 };
    let last_row = band.bottom() - 1_i32;
    let (top, base) = (band.top + 2_i32, last_row - strip - 2_i32);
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
    let mut layers = looks(ctx.sel, ctx.tones.map(|look| look.on)).map(|look| {
        let look = look?;
        let tone = *ctx.tones.get(look.tone.index())?;
        let live = !look.dark && in_range(&tone.tone, note.note);
        Some(Layer {
            look,
            tone,
            env: AmpEnv::of(&tone.tone),
            live,
            gain: tone_gain(&tone.tone, note.velocity, note.note),
            soft_gain: tone_gain(&tone.tone, note.soft, note.note),
            main: DbLine::new(if live {
                look.stroke()
            } else {
                dotted(look.color, 0.7, 2)
            }),
            soft: DbLine::new(dotted(look.color, 0.45, 2)),
            tail: Tail::default(),
            edge: None,
            peak: None,
        })
    });
    let mut sum = DbLine::new(dotted(theme::INK, 0.95, 2));
    let mut sum_soft = DbLine::new(dotted(theme::INK, 0.45, 4));
    let mut sum_tail = Tail::default();
    let sounding = layers.iter().flatten().filter(|layer| layer.live).count();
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
            if layer.live {
                if let (Some(level), Some(y)) = (layer.look.fill, y) {
                    fill(
                        &mut column,
                        (y, fx(base)),
                        shade(layer.look.color, alpha(level)),
                    );
                }
                layer.soft.at(&mut column, axis, layer.soft_gain * env);
            }
            layer.main.stroke.at(&mut column, y);
            layer.tail.see(x, y, base);
            layer.edge = y;
            if let Some(y) = y
                && layer.peak.is_none_or(|(_, high)| y < high)
            {
                layer.peak = Some((x, y));
            }
        }
        if sounding > 0 {
            sum_soft.at(&mut column, axis, total(&layers, note_off, seconds, true));
            let y = sum.at(&mut column, axis, total(&layers, note_off, seconds, false));
            sum_tail.see(x, y, base);
        }
        column.paint(on);
    }
    db_ticks(on, band, axis, band.tall());
    // The tags keep left of the dB numbers.
    let tags = if band.tall() {
        Plot {
            width: db_numbers_left(band) - 2_i32 - band.left,
            ..band
        }
    } else {
        band
    };
    let mut tagged: [Option<TagBox>; 4] = [None; 4];
    for (index, slot) in layers.iter().enumerate() {
        let placed = tagged;
        let Some(spot) = tagged.get_mut(index) else {
            continue;
        };
        let Some(layer) = slot else { continue };
        let color = layer.look.color;
        if let (Some(y), true) = (layer.edge, layer.live) {
            chevron(on, (time.right, px(y)), color);
        }
        let wave = (layer.look.picked && cell == Cell::Wave).then(|| layer.tone.tone.wave.ident());
        if let Some((x, y)) = layer.tail.0 {
            let tone = (layer.look.tone, color);
            *spot = Some(stacked_tag(on, tags, tone, (x, y), wave, &placed));
        }
    }
    // The sum's tag, stacked above any tone's it would touch.
    if let Some((end, _)) = sum_tail.0 {
        let width = label_width(ALL);
        let x = (end + 3_i32).min(tags.right() - 1_i32 - width);
        let seconds = time.seconds_at(end.min(x + width));
        let y = axis.y(db(total(&layers, note_off, seconds, false)));
        let spot = TagBox {
            x,
            y: (px(y) - 3_i32).max(band.top + 8_i32).min(last_row),
            width,
        }
        .clear_of(&tagged, band.top + 8_i32);
        on.label(ALL, spot.x, spot.y, theme::INK);
    }
    for slot in &layers {
        let Some(layer) = slot else { continue };
        let color = layer.look.color;
        if layer.look.picked && cell == Cell::Level {
            let (x, y) = layer.peak.map_or((time.left, base), |(x, y)| (x, px(y)));
            disc(on, band, (x, y.min(base)), Dot::Large, color);
        }
    }
    let rows = keys(on, band, ctx, (&layers, cell), base);
    pan(on, band, ctx, (&layers, cell), rows);
    let mut words = FmtBuf::new();
    let noun = if sounding == 1 { TONE } else { TONES };
    push_number(&mut words, i32::try_from(sounding).unwrap_or(0_i32));
    words.write_str(SPACE).ok();
    words.write_str(noun).ok();
    scale_bar(on, band, time, Some(words.as_str()));
}

/// A tone's light on the strip: full when picked, on ALL or `lit`, else
/// a line; an off tone MID.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn strip_ink(layer: &Layer, sel: ToneSel, lit: bool) -> Rgb565 {
    let level = if layer.look.picked || sel == ToneSel::All || lit {
        Level::Full
    } else {
        Level::Line
    };
    let share = if layer.look.dark { 0.8 } else { alpha(level) };
    shade(layer.look.color, share)
}

/// The keys under the curves, from `base`: one row a tone, LOW to HIGH;
/// C4 marked, a keyboard and the focused note while LOW or HIGH is in
/// focus. The tones' first row.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn keys(
    on: &mut dyn Paint,
    band: Plot,
    ctx: &PictureCtx,
    (layers, cell): (&[Option<Layer>; 4], Cell),
    base: i32,
) -> i32 {
    let (left, right) = (band.left, band.right() - 37_i32);
    let span = fx(right - left);
    let strip_top = base + 3_i32;
    let last_row = band.bottom() - 1_i32;
    let rows = if cell.keys() {
        for x in left..=right {
            let key = px(fx(x - left) / span * 127.0) % 12_i32;
            let black = matches!(key, 1_i32 | 3_i32 | 6_i32 | 8_i32 | 10_i32);
            let color = if black { theme::BG } else { theme::PILL_EDGE };
            on.rect(x, strip_top, 1, 6, color);
        }
        let mut octave = 0_u8;
        while octave <= 127 {
            on.rect(
                px(key_x(octave, (left, span))),
                strip_top,
                1,
                6,
                theme::FAINT,
            );
            octave += 12;
        }
        strip_top + 8_i32
    } else {
        strip_top
    };
    let c4 = px(key_x(ctx.reference.note, (left, span)));
    // C4's line: solid on the keyboard, every other row otherwise.
    let c4_from = if cell.keys() {
        strip_top - 2_i32
    } else {
        strip_top
    };
    for y in c4_from..=last_row {
        if cell.keys() || (y - strip_top) % 2_i32 == 0_i32 {
            on.rect(c4, y, 1, 1, theme::INK2);
        }
    }
    for slot in layers {
        let Some(layer) = slot else { continue };
        let tone = &layer.tone.tone;
        let y = rows + 2_i32 * i32::try_from(layer.look.tone.index()).unwrap_or(0_i32);
        let (low, high) = (tone.low.min(tone.high), tone.low.max(tone.high));
        let light = strip_ink(layer, ctx.sel, false);
        let (from, to) = (px(key_x(low, (left, span))), key_x(high, (left, span)));
        let step = if layer.look.dark { 2_i32 } else { 1_i32 };
        let mut x = from;
        while fx(x) <= to {
            let under = if x == c4 && (cell.keys() || (y - strip_top) % 2_i32 == 0_i32) {
                theme::INK2
            } else {
                theme::BG
            };
            on.rect(x, y, 1, 1, add(under, light));
            x += step;
        }
    }
    if cell.keys() {
        let mut words = FmtBuf::new();
        note_name(&mut words, i32::from(ctx.reference.note));
        boxed(
            on,
            words.as_str(),
            (c4 + 2_i32, strip_top - 2_i32),
            false,
            theme::INK2,
        );
        let tone = &edited(ctx).tone;
        let key = if cell == Cell::Low {
            tone.low
        } else {
            tone.high
        };
        let x = px(key_x(key, (left, span)));
        let color = lit_color(ctx);
        clipped(
            on,
            band,
            (x, strip_top, 1_i32, rows + 8_i32 - strip_top),
            color,
        );
        let mut words = FmtBuf::new();
        note_name(&mut words, i32::from(key));
        let centre = x.max(left + 14_i32).min(right - 14_i32);
        boxed(on, words.as_str(), (centre, strip_top - 2_i32), true, color);
    }
    rows
}

/// Each tone's pan: a tick on its row either side of a centre line, L and
/// R while PAN is focused (mono for now: a level trim only).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn pan(
    on: &mut dyn Paint,
    band: Plot,
    ctx: &PictureCtx,
    (layers, cell): (&[Option<Layer>; 4], Cell),
    rows: i32,
) {
    let last = band.right() - 1_i32;
    let (from, to) = (last - 26_i32, last - 4_i32);
    let centre = (from + to) / 2_i32;
    on.rect(centre, rows - 1_i32, 1, 9, theme::MID);
    let reach = fx(to - from) / 2.0;
    for slot in layers {
        let Some(layer) = slot else { continue };
        let x = px(fx(centre) + f32::from(layer.tone.tone.pan) / 64.0 * reach);
        let y = rows + 2_i32 * i32::try_from(layer.look.tone.index()).unwrap_or(0_i32);
        let light = add(theme::BG, strip_ink(layer, ctx.sel, cell == Cell::Pan));
        clipped(on, band, (x, y, 2_i32, 1_i32), light);
    }
    if cell == Cell::Pan {
        let color = lit_color(ctx);
        on.label(LEFT, from - 7_i32, rows + 7_i32, color);
        let right = (to + 2_i32).min(band.right() - label_width(RIGHT));
        on.label(RIGHT, right, rows + 7_i32, color);
    }
}

/// `key`'s x on the keys strip from `left`, `span` wide (0–127).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn key_x(key: u8, (left, span): (i32, f32)) -> f32 {
    fx(left) + f32::from(key) / 127.0 * span
}
