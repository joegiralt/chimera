// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

use super::OrbitFrame;
use crate::orbit::RingIdx;
use crate::orbit::chords::{ChordRing, harmony};
use crate::ui::draw;
use crate::ui::fmt::FmtBuf;
use crate::ui::theme::{self};
use chimera_theory::{Interval, Note, Stack};

/// The circle's centre and radius, and its note names' radius.
const CIRCLE_X: i32 = theme::SCREEN_W / 2;
const CIRCLE_Y: i32 = 108;
const CIRCLE_R: f32 = 50.0;
const NAMES_R: f32 = 66.0;

/// The point `at` twelfths round from the top, `r` out.
fn round(at: f32, r: f32) -> (i32, i32) {
    draw::polar(CIRCLE_X, CIRCLE_Y, r, at / 12.0)
}

/// ORB › CUSTOM: the twelve notes from the tonic round a circle, named;
/// the set's lit and joined into its shape, the root locked on; the cursor
/// ringed at `cursor` (twelfths from the root, eased, any turn); the set's
/// name and size in the middle.
pub fn circle<D>(d: &mut D, f: &OrbitFrame, cursor: f32)
where
    D: DrawTarget<Color = Rgb565>,
{
    let c = f.chords();
    let set = c.set();
    let ins = || (0..12).filter(move |&i| set.contains(Interval::ALL[i]));
    let count = ins().count();
    if count > 1 {
        for (a, b) in ins().zip(ins().cycle().skip(1)) {
            let ((x0, y0), (x1, y1)) = (round(a as f32, CIRCLE_R), round(b as f32, CIRCLE_R));
            draw::line(d, x0, y0, x1, y1, theme::FAINT, 1);
        }
    }
    for i in 0..12 {
        let (x, y) = round(i as f32, CIRCLE_R);
        let on = set.contains(Interval::ALL[i]);
        match (i, on) {
            (0, _) => draw::dot(d, x, y, 6, theme::INK),
            (_, true) => draw::dot(d, x, y, 5, theme::ACCENT),
            (_, false) => {
                draw::dot(d, x, y, 4, theme::BG);
                draw::ring(d, x, y, 4, theme::MID, 1);
            }
        }
        let name = FmtBuf::of(format_args!("{}", c.tonic.up(Interval::ALL[i])));
        let (lx, ly) = round(i as f32, NAMES_R);
        let ink = if on { theme::INK2 } else { theme::MID };
        draw::text_center(d, &theme::FONT_LABEL, name.as_str(), lx, ly + 4, ink, 0);
    }
    let (x, y) = round(cursor, CIRCLE_R);
    draw::ring(d, x, y, 9, theme::INK, 1);
    let name = FmtBuf::of(format_args!("{set}"));
    draw::text_center(
        d,
        &theme::FONT_VALUE,
        name.as_str(),
        CIRCLE_X,
        CIRCLE_Y + 2,
        theme::INK,
        theme::LABEL_TRACKING,
    );
    let size = FmtBuf::of(format_args!("{count} NOTES"));
    draw::text_center(
        d,
        &theme::FONT_LABEL,
        size.as_str(),
        CIRCLE_X,
        CIRCLE_Y + 16,
        theme::MID,
        theme::LABEL_TRACKING,
    );
}

/// Segment `seg`'s degree as a numeral: "iv", "V7".
pub(super) fn numeral(c: &ChordRing, seg: usize) -> FmtBuf {
    FmtBuf::of(format_args!(
        "{}",
        c.key().degree_label(c.degrees[seg], Stack::Triad)
    ))
}

/// Segment `seg`'s degree's chord by name, under any played one: what
/// DEGREE edits, and what plays once PLAY clears.
pub(super) fn degree_name(c: &ChordRing, seg: usize) -> FmtBuf {
    let mut c = *c;
    c.played[seg] = None;
    chord_name(&c, seg)
}

/// Segment `seg`'s chord by name, a played one's if it has one.
pub(super) fn chord_name(c: &ChordRing, seg: usize) -> FmtBuf {
    FmtBuf::of(format_args!("{}", harmony(c, seg).chord))
}

/// A note by name: "A4", "C#5".
pub(super) fn note_name(n: Note) -> FmtBuf {
    FmtBuf::of(format_args!("{n}"))
}

/// The note `cursor` names, above the tonic.
pub(super) fn cursor_note(f: &OrbitFrame) -> FmtBuf {
    FmtBuf::of(format_args!("{}", f.chords().tonic.up(f.ui.interval())))
}

/// Ring `r`'s Part, one-based.
pub(super) fn part_of(f: &OrbitFrame, r: RingIdx) -> usize {
    f.scene().rings[r.get() as usize].target.part().index() + 1
}
