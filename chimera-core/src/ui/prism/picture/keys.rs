// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! HOME's KEYS (LOW, HIGH or PAN focused): the note's white light enters
//! the prism and splits, each tone a beam that lands on the keyboard over
//! its keys, LOW to HIGH. Light adds, so where beams overlap the keys glow
//! brighter: more tones there, more voices. PAN is a place on a
//! crossfader at the top right, the edited tone's cap among the others'
//! ticks.

use super::amp::{SPACE, TONE, TONES, boxed, edited, in_range, lit_color};
use super::common::{Column, Level, Look, fx, label_width, letter, lit, looks, push_number, px};
use super::home::PAN;
use super::{PictureCtx, Plot};
use crate::addr::Tone;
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
/// A beam's width where it leaves the prism, and the gap between beams.
const BEAM_W: f32 = 3.0;
const BEAM_STEP: f32 = 4.0;
/// The prism's half width at its base.
const PRISM_HALF: i32 = 11;
/// The pan cap's height (the crossfader's, to fit the row).
const CAP_H: i32 = 12;

/// KEYS' geometry in a band.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    band: Plot,
    /// The prism's apex column and row, and its base row: where the
    /// beams leave it.
    apex: (i32, i32),
    exit: i32,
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
            apex: (band.left + band.width / 2_i32, band.top + 18_i32),
            exit: band.top + 37_i32,
            keys: band.bottom() - 26_i32,
        }
    }

    /// Key `key`'s left edge (`KEYS` is the keyboard's right).
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn key_x(self, key: i32) -> f32 {
        fx(self.band.left) + fx(key) * fx(self.band.width) / fx(KEYS)
    }

    /// The key under column `x`.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn key_at(self, x: i32) -> i32 {
        ((x - self.band.left) * KEYS / self.band.width.max(1_i32)).clamp(0_i32, KEYS - 1_i32)
    }

    /// Tone `index`'s beam where it leaves the prism: its left column.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn exit_x(self, index: usize) -> f32 {
        let at = fx(i32::try_from(index).unwrap_or(0_i32));
        fx(self.apex.0) - 1.5 * BEAM_STEP + at * BEAM_STEP - BEAM_W / 2.0
    }
}

/// One tone's beam: from its exit on the prism, `BEAM_W` wide, to its
/// keys on the keyboard, LOW's left edge to HIGH's right.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Beam {
    look: Look,
    /// Its left and right at the prism and at the keyboard.
    top: (f32, f32),
    bottom: (f32, f32),
    low: u8,
    high: u8,
}

impl Beam {
    /// The beam's share `0 … 1` of the way down that covers column `x`,
    /// if any: where its left edge is at or left of `x` and its right at
    /// or right of it.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn covers(&self, x: f32) -> Option<(f32, f32)> {
        let (from_left, to_left) = at_most(self.top.0, self.bottom.0 - self.top.0, x);
        let (from_right, to_right) = at_most(-self.top.1, self.top.1 - self.bottom.1, -x);
        let from = from_left.max(from_right).max(0.0);
        let to = to_left.min(to_right).min(1.0);
        (from <= to).then_some((from, to))
    }

    /// Whether key `key` lies under the beam's landing.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn lands_on(&self, key: i32) -> bool {
        key >= i32::from(self.low) && key <= i32::from(self.high)
    }
}

/// Where `start + share · slope ≤ limit` for `share` in `0 … 1`, as a
/// span of shares (empty when `from > to`).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn at_most(start: f32, slope: f32, limit: f32) -> (f32, f32) {
    if slope > 0.0 {
        (0.0, (limit - start) / slope)
    } else if slope < 0.0 {
        ((limit - start) / slope, 1.0)
    } else if start <= limit {
        (0.0, 1.0)
    } else {
        (1.0, 0.0)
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
    let shown = looks(ctx.sel, ctx.tones.map(|tone| tone.on));
    let beams = shown.map(|look| {
        let look = look?;
        let tone = ctx.tones.get(look.tone.index())?.tone;
        let (low, high) = (tone.low.min(tone.high), tone.low.max(tone.high));
        let exit = lay.exit_x(look.tone.index());
        Some(Beam {
            look,
            top: (exit, exit + BEAM_W),
            bottom: (
                lay.key_x(i32::from(low)),
                lay.key_x(i32::from(high) + 1_i32) - 1.0,
            ),
            low,
            high,
        })
    });
    light(on, lay, &beams, ctx);
    edges(on, lay, &beams, (ctx, focus));
    prism(on, lay);
    readout(on, lay, ctx);
    pan(on, band, ctx, focus);
}

/// The light, a column at a time: the prism's glass, each beam's fan
/// added (so overlaps glow brighter), the keyboard and the light it
/// lands with.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn light(on: &mut dyn Paint, lay: Layout, beams: &[Option<Beam>; 4], ctx: &PictureCtx) {
    let (apex_x, apex_y) = lay.apex;
    let fall = fx(lay.keys - lay.exit);
    let one = ctx.sel != ToneSel::All;
    for x in lay.band.left..lay.band.right() {
        let mut column = Column::new(lay.band, x);
        // The glass: inside the triangle from the apex to the base.
        let reach = (x - apex_x).abs();
        if reach <= PRISM_HALF {
            let from = apex_y + reach * (lay.exit - 1_i32 - apex_y) / PRISM_HALF;
            column.span((from, lay.exit - 1_i32), theme::INK, Level::Faint);
        }
        for beam in beams.iter().flatten().filter(|beam| !beam.look.dark) {
            let Some((from, to)) = beam.covers(fx(x)) else {
                continue;
            };
            let level = if one && beam.look.picked {
                Level::Fill
            } else {
                Level::Faint
            };
            let rows = (lay.exit + px(from * fall), lay.exit + px(to * fall) - 1_i32);
            if rows.1 >= rows.0 {
                column.span(rows, beam.look.color, level);
            }
        }
        let key = lay.key_at(x);
        let white = if black(key) { BLACK_H } else { 0_i32 };
        let start = key % 12_i32 == 0_i32 && x == px(lay.key_x(key));
        for row in 0_i32..KEYBOARD_H {
            let color = if start {
                theme::FAINT
            } else if row < white {
                theme::BG
            } else {
                theme::PILL_EDGE
            };
            column.set(lay.keys + row, color);
        }
        for beam in beams.iter().flatten().filter(|beam| !beam.look.dark) {
            if beam.lands_on(key) {
                let level = if one && beam.look.picked {
                    Level::Line
                } else {
                    Level::Glow
                };
                column.span(
                    (lay.keys, lay.keys + KEYBOARD_H - 1_i32),
                    beam.look.color,
                    level,
                );
            }
        }
        column.paint(on);
    }
}

/// Each beam's edges and letter; the focused edge (LOW's left, HIGH's
/// right) in full ink with its note boxed over the keyboard.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn edges(
    on: &mut dyn Paint,
    lay: Layout,
    beams: &[Option<Beam>; 4],
    (ctx, focus): (&PictureCtx, Focus),
) {
    let fall = lay.keys - 1_i32;
    for (beam, step) in beams.iter().flatten().zip(0_u8..) {
        let color = if beam.look.dark {
            theme::MID
        } else {
            lit(beam.look.color, Level::Line)
        };
        let lit_edge = |edge: Focus| (beam.look.picked || ctx.sel == ToneSel::All) && focus == edge;
        let left_ink = if lit_edge(Focus::Low) {
            beam.look.color
        } else {
            color
        };
        let right_ink = if lit_edge(Focus::High) {
            beam.look.color
        } else {
            color
        };
        on.line(px(beam.top.0), lay.exit, px(beam.bottom.0), fall, left_ink);
        on.line(px(beam.top.1), lay.exit, px(beam.bottom.1), fall, right_ink);
        if beam.look.dark {
            continue;
        }
        // Each letter its own way down, so tones alike never share a spot.
        let share = 0.25 + 0.18 * f32::from(step);
        let middle = (beam.bottom.0 + beam.bottom.1) / 2.0;
        let start = (beam.top.0 + beam.top.1) / 2.0;
        let x = px(start + share * (middle - start));
        let y = lay.exit + px(share * fx(lay.keys - lay.exit)) + 3_i32;
        let ink = if beam.look.picked {
            theme::INK
        } else {
            beam.look.color
        };
        boxed(on, letter(beam.look.tone), (x, y), true, ink);
    }
    let key = match focus {
        Focus::Low => Some(edited(ctx).tone.low),
        Focus::High => Some(edited(ctx).tone.high),
        Focus::Pan => None,
    };
    if let Some(key) = key {
        let edge = match focus {
            Focus::High => lay.key_x(i32::from(key) + 1_i32) - 1.0,
            Focus::Low | Focus::Pan => lay.key_x(i32::from(key)),
        };
        let mut words = FmtBuf::new();
        note_name(&mut words, i32::from(key));
        let half = label_width(words.as_str()) / 2_i32 + 2_i32;
        let x = px(edge)
            .max(lay.band.left + half)
            .min(lay.band.right() - half);
        boxed(
            on,
            words.as_str(),
            (x, lay.keys - 2_i32),
            true,
            lit_color(ctx),
        );
    }
}

/// The prism's outline, the white light coming in from the left, and
/// under the keyboard C2, C4 (the note played, marked) and C6.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn prism(on: &mut dyn Paint, lay: Layout) {
    let (apex_x, apex_y) = lay.apex;
    let base = lay.exit - 1_i32;
    let (left, right) = (apex_x - PRISM_HALF, apex_x + PRISM_HALF);
    on.line(apex_x, apex_y, left, base, theme::MID);
    on.line(apex_x, apex_y, right, base, theme::MID);
    on.line(left, base, right, base, theme::MID);
    // The note's light meets the left face a little below its middle.
    let hit = (
        apex_x - PRISM_HALF / 2_i32 - 1_i32,
        (apex_y + base) / 2_i32 + 1_i32,
    );
    let from = lay.band.left + 2_i32;
    on.line(from, hit.1 + 6_i32, hit.0, hit.1, theme::INK);
    on.line(from, hit.1 + 7_i32, hit.0, hit.1 + 1_i32, theme::INK2);
    let baseline = lay.keys + KEYBOARD_H + 9_i32;
    for octave in [3_i32, 5_i32, 7_i32] {
        let key = octave * 12_i32;
        let x = px(lay.key_x(key) + fx(lay.band.width) / fx(KEYS) / 2.0);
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
