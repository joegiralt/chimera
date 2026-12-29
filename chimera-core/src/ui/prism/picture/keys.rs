// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! HOME's KEYS (LOW, HIGH or PAN focused): each tone's keys as a bar of
//! its light over the keyboard, A on top to D, LOW to HIGH; a tone that is
//! off a dotted outline, as MIX draws it. With LOW or HIGH focused the
//! edited edge is lit white and its note named over the keyboard. PAN is a
//! place on a crossfader at the top right, the edited tone's cap among
//! the others' ticks.

use embedded_graphics::pixelcolor::Rgb565;

use super::amp::{OFF, SPACE, TONE, TONES, boxed, edited, in_range, lit_color};
use super::common::{Level, add, dotted_box, fx, label_width, letter, lit, looks, push_number, px};
use super::home::PAN;
use super::{PictureCtx, Plot};
use crate::addr::Tone;
use crate::dsp::prism::params::ToneParams;
use crate::ui::fmt::FmtBuf;
use crate::ui::prism::ToneSel;
use crate::ui::prism::colour::ink;
use crate::ui::saver::note_name;
use crate::ui::tape_strip::Paint;
use crate::ui::theme;

/// KEYS' cell in focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Focus {
    Low,
    High,
    Pan,
}

/// The keyboard's keys, 0–127.
const KEYS: i32 = 128;
/// The keyboard's height, and a black key's.
const KEYBOARD_H: i32 = 12;
const BLACK_H: i32 = 8;
/// The letters' column, left of the keyboard and the bars.
const GUTTER: i32 = 10;
/// The first bar's top from the band's, the pitch between bars and a
/// bar's height.
const FIRST: i32 = 19;
const PITCH: i32 = 22;
const BAR_H: i32 = 13;
/// A lit edge's width.
const EDGE_W: i32 = 2;
/// The pan cap's height (the crossfader's, to fit the row).
const CAP_H: i32 = 12;

/// KEYS' geometry in a band.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    band: Plot,
    /// The keyboard's left column and width, the bars' too.
    left: i32,
    width: i32,
    /// The keyboard's top row.
    keys: i32,
}

impl Layout {
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn of(band: Plot) -> Layout {
        Layout {
            band,
            left: band.left + GUTTER,
            width: band.width - GUTTER,
            keys: band.bottom() - 26_i32,
        }
    }

    /// Key `key`'s left column (`KEYS` is the keyboard's right).
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn key_x(self, key: i32) -> i32 {
        self.left + key * self.width / KEYS
    }

    /// Tone row `row`'s top, 0 (A) to 3 (D).
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn row_top(self, row: i32) -> i32 {
        self.band.top + FIRST + row * PITCH
    }

    /// The columns of `tone`'s keys, LOW's left to HIGH's right.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn span(self, tone: &ToneParams) -> (i32, i32) {
        let (low, high) = (tone.low.min(tone.high), tone.low.max(tone.high));
        (
            self.key_x(i32::from(low)),
            self.key_x(i32::from(high) + 1_i32) - 1_i32,
        )
    }
}

/// Whether key `key` is black.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn black(key: i32) -> bool {
    matches!(key % 12_i32, 1_i32 | 3_i32 | 6_i32 | 8_i32 | 10_i32)
}

/// KEYS' picture of `ctx` in `band`, onto `on`, `focus` in focus.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub(super) fn draw(on: &mut dyn Paint, band: Plot, ctx: &PictureCtx, focus: Focus) {
    let lay = Layout::of(band);
    middle_c(on, lay);
    let shown = looks(ctx.sel, ctx.tones.map(|tone| tone.on));
    for (id, (tone, row)) in Tone::ALL.into_iter().zip(ctx.tones.iter().zip(0_i32..)) {
        let look = shown.iter().flatten().find(|look| look.tone == id);
        let top = lay.row_top(row);
        let (from, to) = lay.span(&tone.tone);
        let letter_ink = match look.filter(|look| !look.dark) {
            Some(look) => {
                let ink = lit(look.color, look.level);
                on.rect(from, top, to - from + 1_i32, BAR_H, ink);
                ink
            }
            None => {
                off_row(on, (from, to), top);
                theme::MID
            }
        };
        on.label(
            letter(id),
            band.left,
            top + BAR_H / 2_i32 + 4_i32,
            letter_ink,
        );
        // The edited edge: the picked tone's, on ALL every sounding tone's.
        let edits = look.is_some_and(|look| look.picked) || (ctx.sel == ToneSel::All && tone.on);
        let edge = match focus {
            Focus::Low => Some(from),
            Focus::High => Some(to + 1_i32 - EDGE_W),
            Focus::Pan => None,
        };
        if let Some(x) = edge.filter(|_| edits) {
            on.rect(x, top, EDGE_W, BAR_H, theme::INK);
        }
    }
    keyboard(on, lay, ctx);
    note(on, lay, ctx, focus);
    octaves(on, lay);
    readout(on, lay, ctx);
    pan(on, band, ctx, focus);
}

/// An off tone's row: a dotted outline over its keys, OFF in it where it
/// fits.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn off_row(on: &mut dyn Paint, (from, to): (i32, i32), top: i32) {
    let width = to - from + 1_i32;
    dotted_box(on, (from, top), (width, BAR_H), theme::MID);
    let words = label_width(OFF);
    if words + 4_i32 <= width {
        on.label(
            OFF,
            from + (width - words) / 2_i32,
            top + BAR_H / 2_i32 + 4_i32,
            theme::MID,
        );
    }
}

/// C4, the note played, a dotted line down through the bars: the tones
/// it crosses are the ones it plays.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn middle_c(on: &mut dyn Paint, lay: Layout) {
    let x = lay.key_x(60_i32);
    let mut y = lay.row_top(0_i32) - 2_i32;
    while y < lay.keys - 3_i32 {
        on.rect(x, y, 1, 1, theme::FAINT);
        y += 3_i32;
    }
}

/// The keyboard, each C's left edge marked; with one tone picked its
/// keys glow in its ink.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn keyboard(on: &mut dyn Paint, lay: Layout, ctx: &PictureCtx) {
    let glow = match ctx.sel {
        ToneSel::One(tone) => ctx
            .tones
            .get(tone.index())
            .filter(|look| look.on)
            .map(|look| (look.tone, lit(ink(tone), Level::Glow))),
        ToneSel::All => None,
    };
    let lit_key = |key: i32, color: Rgb565| match glow {
        Some((tone, light)) if in_range(&tone, u8::try_from(key).unwrap_or(0)) => add(color, light),
        Some(_) | None => color,
    };
    for key in 0_i32..KEYS {
        let x = lay.key_x(key);
        let width = lay.key_x(key + 1_i32) - x;
        let white = lit_key(key, theme::PILL_EDGE);
        if black(key) {
            on.rect(x, lay.keys, width, BLACK_H, lit_key(key, theme::BG));
            on.rect(x, lay.keys + BLACK_H, width, KEYBOARD_H - BLACK_H, white);
        } else {
            on.rect(x, lay.keys, width, KEYBOARD_H, white);
        }
        if key % 12_i32 == 0_i32 {
            on.rect(x, lay.keys, 1, KEYBOARD_H, theme::FAINT);
        }
    }
}

/// With LOW or HIGH focused, the edited tone's note at its edge, boxed
/// over the keyboard, and its key lit.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn note(on: &mut dyn Paint, lay: Layout, ctx: &PictureCtx, focus: Focus) {
    let tone = &edited(ctx).tone;
    let (from, to) = lay.span(tone);
    let (key, edge) = match focus {
        Focus::Low => (tone.low.min(tone.high), from),
        Focus::High => (tone.low.max(tone.high), to),
        Focus::Pan => return,
    };
    let color = lit_color(ctx);
    let at = lay.key_x(i32::from(key));
    on.rect(
        at,
        lay.keys,
        lay.key_x(i32::from(key) + 1_i32) - at,
        KEYBOARD_H,
        color,
    );
    let mut words = FmtBuf::new();
    note_name(&mut words, i32::from(key));
    let half = label_width(words.as_str()) / 2_i32 + 2_i32;
    let x = edge.max(lay.band.left + half).min(lay.band.right() - half);
    boxed(on, words.as_str(), (x, lay.keys - 2_i32), true, color);
}

/// Under the keyboard C2, C4 (the note played, marked) and C6.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn octaves(on: &mut dyn Paint, lay: Layout) {
    let baseline = lay.keys + KEYBOARD_H + 9_i32;
    for octave in [3_i32, 5_i32, 7_i32] {
        let key = octave * 12_i32;
        let x = (lay.key_x(key) + lay.key_x(key + 1_i32)) / 2_i32;
        let mut words = FmtBuf::new();
        note_name(&mut words, key);
        let reference = key == 60_i32;
        let ink = if reference { theme::INK2 } else { theme::MID };
        if reference {
            on.rect(x, lay.keys - 3_i32, 1, KEYBOARD_H + 4_i32, theme::INK2);
        }
        let width = label_width(words.as_str());
        on.label(words.as_str(), x - width / 2_i32, baseline, ink);
    }
}

/// The note and how many tones it plays, top left: `C4 · 3 TONES`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn readout(on: &mut dyn Paint, lay: Layout, ctx: &PictureCtx) {
    use core::fmt::Write;
    let note = ctx.reference.note;
    let playing = ctx
        .tones
        .iter()
        .filter(|tone| tone.on && in_range(&tone.tone, note))
        .count();
    let y = lay.band.top + 9_i32;
    let mut words = FmtBuf::new();
    note_name(&mut words, i32::from(note));
    on.label(words.as_str(), lay.band.left, y, theme::INK2);
    let x = lay.band.left + label_width(words.as_str()) + 2_i32;
    on.rect(x, y - 3_i32, 1, 1, theme::MID);
    let mut count = FmtBuf::new();
    push_number(&mut count, i32::try_from(playing).unwrap_or(0_i32));
    count.write_str(SPACE).ok();
    count
        .write_str(if playing == 1 { TONE } else { TONES })
        .ok();
    on.label(count.as_str(), x + 5_i32, y, theme::MID);
}

/// PAN as a place: a crossfader at the band's top right, each tone's pan
/// a tick on its track and the edited tone's a cap, lit while PAN is
/// focused (a level trim while the voice is mono, chimera#138).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn pan(on: &mut dyn Paint, band: Plot, ctx: &PictureCtx, focus: Focus) {
    let width = theme::XF_W;
    let left = band.right() - 2_i32 - width;
    let middle = band.top + 7_i32;
    let travel = fx(width - theme::XF_CAP_W);
    let place =
        |pan: i8| left + theme::XF_CAP_W / 2_i32 + px((f32::from(pan) + 64.0) / 127.0 * travel);
    let half_track = theme::XF_TRACK_H / 2_i32;
    on.rect(
        left,
        middle - half_track,
        width,
        theme::XF_TRACK_H,
        theme::FAINT,
    );
    on.rect(
        left + width / 2_i32 - 1_i32,
        middle - 5_i32,
        2,
        11,
        theme::MID,
    );
    for (tone, id) in ctx.tones.iter().zip(Tone::ALL) {
        if tone.on {
            let x = place(tone.tone.pan);
            let tick = lit(ink(id), Level::Line);
            on.rect(x, middle - half_track, 1, theme::XF_TRACK_H, tick);
        }
    }
    let lit_pan = focus == Focus::Pan;
    let cap = if lit_pan {
        lit_color(ctx)
    } else {
        lit(lit_color(ctx), Level::Line)
    };
    let x = place(edited(ctx).tone.pan) - theme::XF_CAP_W / 2_i32;
    let top = middle - CAP_H / 2_i32;
    on.rect(x, top, theme::XF_CAP_W, CAP_H, cap);
    on.rect(
        x + 2_i32,
        middle - 1_i32,
        theme::XF_CAP_W - 4_i32,
        2,
        theme::BG,
    );
    let word = if lit_pan { lit_color(ctx) } else { theme::MID };
    on.label(PAN, left - 4_i32 - label_width(PAN), middle + 4_i32, word);
}
