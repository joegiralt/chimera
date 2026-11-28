// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt::Write;

use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

use super::OrbitFrame;
use super::custom_page::note_name;
use crate::orbit::RingIdx;
use crate::orbit::ring::{ACCENT_BOOST, NoteMode, Ring};
use crate::ui::draw;
use crate::ui::fmt::FmtBuf;
use crate::ui::theme::{self, VIZ_BAND_MID as MID, VIZ_LEFT, VIZ_RIGHT};
use chimera_theory::Note;
use u8g2_fonts::FontRenderer;

/// The band's width a step or a chip shares.
pub(super) const BAND_W: f32 = (VIZ_RIGHT - VIZ_LEFT) as f32;

/// RING · RHYTHM: every step a dot on the band's line, a hit filled as far
/// as CHANCE lets it sound, an accent ringed, the step under the clock lit;
/// all dark while MUTE holds it. A tick marks step 1, so ROTATE reads.
pub fn rhythm<D>(d: &mut D, f: &OrbitFrame, r: RingIdx)
where
    D: DrawTarget<Color = Rgb565>,
{
    let ring = &f.scene().rings[r.get() as usize].ring;
    let mask = f.hits(r);
    let n = mask.steps().get() as usize;
    let now = f.now(r);
    let w = BAND_W / n as f32;
    let x = |at: f32| VIZ_LEFT + (w * at) as i32;
    let hit_r = ((w / 2.0) as i32 - 1).clamp(2, 5);
    let rest_r = if w >= 6.0 { 2 } else { 1 };
    let accented = ring.accents_on(mask);
    let odds = ring.chance.get() as f32 / 100.0;
    // A hit's filled core: as wide as CHANCE lets it sound.
    let core = libm::roundf(hit_r as f32 * libm::sqrtf(odds)) as i32;
    let (hit, rest, accent) = if ring.mute {
        (theme::PILL_EDGE, theme::FAINT, theme::PILL_EDGE)
    } else {
        (theme::ACCENT, theme::BAR_REST, theme::INK2)
    };
    for i in 0..n {
        let cx = x(i as f32 + 0.5);
        if now == Some(i) {
            let x0 = x(i as f32);
            draw::fill_rect(
                d,
                x0,
                MID - 16,
                x(i as f32 + 1.0) - x0,
                32,
                theme::ACCENT_SOFT,
            );
        }
        if !mask.is_hit(i) {
            draw::dot(d, cx, MID, rest_r, rest);
            continue;
        }
        let c = if now == Some(i) && !ring.mute {
            theme::INK
        } else {
            hit
        };
        if odds >= 1.0 {
            draw::dot(d, cx, MID, hit_r, c);
        } else {
            draw::ring(d, cx, MID, hit_r, c, 1);
            if core > 0 {
                draw::dot(d, cx, MID, core, c);
            }
        }
        if accented.is_hit(i) {
            draw::ring(d, cx, MID, hit_r + 3, accent, 1);
        }
    }
    draw::fill_rect(d, x(0.5), MID + 12, 1, 4, theme::MID);
}

/// The line atop VOICE's and NOTES' bands.
const LINE_Y: i32 = theme::VIZ_BAND_TOP + 13;

/// A line atop the band, in the labels' voice, from its parts (a
/// `FmtBuf` holds 32 bytes); untracked when tracked it would not fit.
fn band_line<D>(d: &mut D, parts: &[&str])
where
    D: DrawTarget<Color = Rgb565>,
{
    let font = &theme::FONT_LABEL;
    let width = |t| {
        parts
            .iter()
            .map(|s| draw::text_width(font, s, t))
            .sum::<i32>()
    };
    let tracking = if width(theme::LABEL_TRACKING) <= VIZ_RIGHT - VIZ_LEFT {
        theme::LABEL_TRACKING
    } else {
        0
    };
    let mut x = VIZ_LEFT;
    for s in parts {
        draw::text_tracked(d, font, s, x, LINE_Y, theme::MID, tracking);
        x += draw::text_width(font, s, tracking);
    }
}

/// VOICE's bars stand on this line, at most this tall.
const BARS_BASE: i32 = theme::VIZ_BAND_BOTTOM - 6;
const BARS_H: f32 = 40.0;

/// RING · VOICE: each hit a bar as long as GATE holds it, as tall as its
/// velocity, an accent taller (VEL + 30) and in INK2; a rest a dot; the
/// step under the clock lit; all dark while MUTE holds it. Above, the
/// register OCTAVE and RANGE span, and what an accent adds.
pub fn voice<D>(d: &mut D, f: &OrbitFrame, r: RingIdx)
where
    D: DrawTarget<Color = Rgb565>,
{
    let ring = &f.scene().rings[r.get() as usize].ring;
    let mut line = FmtBuf::new();
    let (lo, hi) = register(ring);
    let _ = write!(line, "{lo} TO {hi}");
    if ring.accent() > 0 {
        let _ = write!(line, " · ACCENT +{ACCENT_BOOST} VEL");
    }
    band_line(d, &[line.as_str()]);

    let mask = f.hits(r);
    let n = mask.steps().get() as usize;
    let now = f.now(r);
    let w = BAND_W / n as f32;
    let x = |at: f32| VIZ_LEFT + (w * at) as i32;
    let accented = ring.accents_on(mask);
    let gate = ring.gate.get() as f32 / 100.0;
    let (hit, accent, rest) = if ring.mute {
        (theme::PILL_EDGE, theme::PILL_EDGE, theme::FAINT)
    } else {
        (theme::ACCENT, theme::INK2, theme::BAR_REST)
    };
    let top = BARS_BASE - BARS_H as i32 - 2;
    for i in 0..n {
        let x0 = x(i as f32);
        let cell = x(i as f32 + 1.0) - x0;
        if now == Some(i) {
            draw::fill_rect(d, x0, top, cell, BARS_BASE + 3 - top, theme::ACCENT_SOFT);
        }
        if !mask.is_hit(i) {
            draw::dot(d, x0 + cell / 2, BARS_BASE, 1, rest);
            continue;
        }
        let acc = accented.is_hit(i);
        let vel = if acc {
            ring.velocity.get().saturating_add(ACCENT_BOOST).min(127)
        } else {
            ring.velocity.get()
        };
        let h = libm::roundf(BARS_H * vel as f32 / 127.0).max(1.0) as i32;
        let bw = libm::roundf((cell - 2) as f32 * gate).max(1.0) as i32;
        let c = match (now == Some(i) && !ring.mute, acc) {
            (true, _) => theme::INK,
            (false, true) => accent,
            (false, false) => hit,
        };
        draw::fill_rect(d, x0 + 1, BARS_BASE - h, bw, h, c);
    }
    draw::fill_rect(
        d,
        VIZ_LEFT,
        BARS_BASE + 1,
        VIZ_RIGHT - VIZ_LEFT,
        1,
        theme::FAINT,
    );
}

/// The lowest and highest notes of a ring's register: OCTAVE's C, up
/// RANGE + 1 octaves.
fn register(ring: &Ring) -> (Note, Note) {
    let lo = ring.octave.low();
    let hi = lo.get() as u16 + 12 * (ring.range.octaves() as u16 + 1) - 1;
    (lo, Note::new(hi.min(127) as u8).unwrap_or(Note::MAX))
}

/// What NOTES says of a ring: a pool's size against the hits, and how
/// many hits until the walk and the hits line up again (`-` for RANDOM,
/// which never does); a STEP ring's steps and hits, which come round
/// with the ring. In two parts, each within a `FmtBuf`.
pub fn notes_line(r: &Ring) -> (FmtBuf, FmtBuf) {
    let (mut head, mut tail) = (FmtBuf::new(), FmtBuf::new());
    let hits = r.hits_mask().hits();
    match r.mode {
        NoteMode::Pool => {
            let _ = write!(head, "POOL {} · HITS {hits} · ", r.pool.len());
            let _ = match r.comes_round_in() {
                Some(n) => write!(tail, "COMES ROUND IN {n}"),
                None => tail.write_str("COMES ROUND IN -"),
            };
        }
        NoteMode::Step => {
            let _ = write!(head, "STEPS {} · HITS {hits}", r.fill().steps().get());
        }
    }
    (head, tail)
}

/// NOTES' chips: their top and height, the gap between them, and the
/// scroll's line under them.
pub const NOTE_TOP: i32 = theme::VIZ_BAND_TOP + 21;
pub const NOTE_H: i32 = 34;
const NOTE_GAP: i32 = 4;
const SCROLL_Y: i32 = NOTE_TOP + NOTE_H + 6;
const _: () = assert!(SCROLL_Y + 2 < theme::VIZ_BAND_BOTTOM);
/// NOTES shows this many chips at most: a longer STEP ring scrolls.
pub const CHIPS_SHOWN: usize = 8;

/// The chips on show of `n`, `sel` among them: eight from a multiple of
/// eight, so a page is a bar of a 16th ring; the last eight at the end.
pub fn chip_window(sel: usize, n: usize) -> core::ops::Range<usize> {
    let shown = n.min(CHIPS_SHOWN);
    let first = (sel / CHIPS_SHOWN * CHIPS_SHOWN).min(n - shown);
    first..first + shown
}

/// A chip's name keeps this clear of each edge.
const NOTE_PAD: i32 = 1;

/// The font of chips `cw` wide, by their width alone, so no turn of NOTE
/// changes it (private #961): the largest every name from C0 up fits.
pub fn chip_font(cw: i32) -> Option<&'static FontRenderer> {
    [&theme::FONT_VALUE, &theme::FONT_LABEL_BOLD]
        .into_iter()
        .find(|&font| chip_fits(font, cw, FIRST_NAMED))
}

/// The lowest note every chip names: below it an octave reads `-1`, a
/// character more, and a chip too narrow for one marks its pitch.
const FIRST_NAMED: u8 = 12;

fn chip_fits(font: &FontRenderer, cw: i32, from: u8) -> bool {
    // Octaves differ by a digit, and the digits are one width.
    (from..from + 12)
        .filter_map(Note::new)
        .all(|n| draw::text_width(font, note_name(n).as_str(), 0) <= cw - 2 * NOTE_PAD)
}

/// RING · NOTES: the line, then the pool as chips, each named; a STEP
/// ring's steps instead, a hit's filled, a rest's outlined, the step under
/// the clock lit, eight at a time with the selected one among them and a
/// scroll line under them. The chip NOTE edits is outlined in INK2. A chip
/// too narrow for its name (`chip_font`) marks its pitch in the register
/// by height.
pub fn notes<D>(d: &mut D, f: &OrbitFrame, r: RingIdx)
where
    D: DrawTarget<Color = Rgb565>,
{
    let sr = &f.scene().rings[r.get() as usize];
    let ring = &sr.ring;
    let (head, tail) = notes_line(ring);
    band_line(d, &[head.as_str(), tail.as_str()]);
    let (all, sel) = (sr.chips(), f.ui.chip_of(sr));
    let shown = chip_window(sel, all);
    let n = shown.len() as i32;
    // Each chip a slot of the band, laid at fractional x so the row
    // spans it; `cw` the narrowest, for the font and the corners.
    let slot = (BAND_W + NOTE_GAP as f32) / n as f32;
    let left = |i: i32| VIZ_LEFT + libm::roundf(slot * i as f32) as i32;
    let cw = libm::floorf(slot) as i32 - NOTE_GAP;
    let radius = (cw / 2).clamp(1, 5) as u32;
    let mask = f.hits(r);
    let now = f.now(r);
    let (lo, hi) = register(ring);
    let step = ring.mode == NoteMode::Step;
    let font = chip_font(cw);
    for (k, i) in shown.clone().enumerate() {
        let x = left(k as i32);
        let cw = left(k as i32 + 1) - NOTE_GAP - x;
        let (fill, ink) = match (step, step && mask.is_hit(i), now == Some(i)) {
            (true, _, true) => (Some(theme::ACCENT), theme::BG),
            (true, false, _) => (None, theme::MID),
            _ => (Some(theme::ACCENT_SOFT), theme::INK),
        };
        match fill {
            Some(c) => draw::round_rect(d, x, NOTE_TOP, cw, NOTE_H, radius, c),
            None => draw::round_outline(d, x, NOTE_TOP, cw, NOTE_H, radius, theme::FAINT),
        }
        if i == sel {
            draw::round_outline(d, x, NOTE_TOP, cw, NOTE_H, radius, theme::INK2);
        }
        let note = sr.chip(i);
        let name = note_name(note);
        match font.filter(|f| draw::text_width(f, name.as_str(), 0) <= cw - 2 * NOTE_PAD) {
            Some(font) => {
                let y = NOTE_TOP + NOTE_H / 2 + 5;
                draw::text_center(d, font, name.as_str(), x + cw / 2, y, ink, 0);
            }
            None => {
                let span = (hi.get() - lo.get()).max(1) as f32;
                let at = (note.get().clamp(lo.get(), hi.get()) - lo.get()) as f32 / span;
                let y = NOTE_TOP + NOTE_H - 4 - libm::roundf(at * (NOTE_H - 8) as f32) as i32;
                draw::fill_rect(d, x + 1, y, (cw - 2).max(1), 2, ink);
            }
        }
    }
    if shown.len() < all {
        let x = |i: usize| VIZ_LEFT + (BAND_W * i as f32 / all as f32) as i32;
        draw::fill_rect(d, VIZ_LEFT, SCROLL_Y, VIZ_RIGHT - VIZ_LEFT, 1, theme::FAINT);
        let x0 = x(shown.start);
        draw::fill_rect(d, x0, SCROLL_Y - 1, x(shown.end) - x0, 3, theme::MID);
    }
}
