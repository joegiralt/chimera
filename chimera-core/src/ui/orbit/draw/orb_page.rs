// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

use super::OrbitFrame;
use super::custom_page::part_of;
use crate::orbit::{RINGS, RingIdx};
use crate::part::NUMERALS;
use crate::ui::draw;
use crate::ui::fmt::FmtBuf;
use crate::ui::theme::{self};

/// ORB's centre.
pub const ORB_CX: i32 = theme::SCREEN_W / 2;
pub const ORB_CY: i32 = 116;
/// The progression band's middle radius, and its width.
pub const BAND_R: i32 = 66;
/// Ring 1's radius, and the step in from one ring to the next.
const RING1_R: i32 = 56;
const RING_STEP: i32 = 9;

/// Ring `r`'s radius on ORB: ring 1 outermost.
pub const fn ring_r(r: RingIdx) -> i32 {
    RING1_R - RING_STEP * r.get() as i32
}

/// The point `turn` (0..1, clockwise from the top) round ORB, `radius` out.
pub fn orb_xy(turn: f32, radius: f32) -> (i32, i32) {
    draw::polar(ORB_CX, ORB_CY, radius, turn)
}

/// The progression band's width and the gap between its segments.
const BAND_W_PX: u32 = 5;
const BAND_GAP_DEG: f32 = 4.0;
/// The sweep runs from here out to inside the band.
const HAND_IN: f32 = 10.0;

/// ORB: the key, the loop and the tempo over everything; the progression
/// round the outside, the segment playing lit; the selected ring's track;
/// the sweep at the bar's phase; inside, each ring's steps round its own
/// circle (ring 1 outermost), a hit filled, an accent ringed, the step
/// under the clock lit and flashing as it fires, its Part at its top; a
/// muted ring dark.
pub fn orb<D>(d: &mut D, f: &OrbitFrame, sel: RingIdx)
where
    D: DrawTarget<Color = Rgb565>,
{
    let c = f.chords();
    let st = &f.ui.status;
    let bars = c.bars.get();
    let mut line = FmtBuf::new();
    let plural = if bars == 1 { "" } else { "S" };
    let (bpm, source) = f.tempo();
    let _ = write!(
        line,
        "{} {} · {bars} BAR{plural} · {} {source}",
        c.tonic,
        c.scale.name(),
        bpm.get()
    );
    draw::text_tracked(
        d,
        &theme::FONT_LABEL,
        line.as_str(),
        theme::MARGIN_X,
        theme::BIGVIZ_STATUS_Y,
        theme::MID,
        theme::LABEL_TRACKING,
    );

    let segs = c.segs.get() as usize;
    let each = 360.0 / segs as f32;
    let gap = if segs > 1 { BAND_GAP_DEG } else { 0.0 };
    let playing = st.running.then_some(st.seg as usize);
    for s in 0..segs {
        let lit = if playing == Some(s) {
            theme::ACCENT
        } else {
            theme::ACCENT_SOFT
        };
        let start = -90.0 + each * s as f32 + gap / 2.0;
        draw::arc(d, ORB_CX, ORB_CY, BAND_R, BAND_W_PX, start, each - gap, lit);
    }

    draw::ring(d, ORB_CX, ORB_CY, ring_r(sel), theme::FAINT, 1);
    let turn = f.ui.anim.sweep();
    let (x0, y0) = orb_xy(turn, HAND_IN);
    let (x1, y1) = orb_xy(turn, (BAND_R - BAND_W_PX as i32) as f32);
    draw::line(d, x0, y0, x1, y1, theme::MID, 1);

    for r in RingIdx::ALL {
        orb_ring(d, f, r);
    }
}

/// A ring's Part label: this far beside the ring's top, its baseline this
/// far under it; the innermost's baseline this far under, in the middle.
const PART_GAP: i32 = 4;
const PART_DY: i32 = 3;
const PART_IN: i32 = 12;

/// One ring's steps round its circle on ORB, its Part by where it starts.
fn orb_ring<D>(d: &mut D, f: &OrbitFrame, r: RingIdx)
where
    D: DrawTarget<Color = Rgb565>,
{
    let ring = &f.scene().rings[r.get() as usize].ring;
    let mask = f.hits(r);
    let n = mask.steps().get() as usize;
    let now = f.now(r);
    let accented = ring.accents_on(mask);
    let flash = f.ui.anim.flash(r) as i32;
    let (hit, rest, accent) = if ring.mute {
        (theme::PILL_EDGE, theme::FAINT, theme::PILL_EDGE)
    } else {
        (theme::ACCENT, theme::BAR_REST, theme::INK2)
    };
    let radius = ring_r(r) as f32;
    // Its Part by where it starts, dimmed with it: rings 1 and 3 left, 2
    // and 4 right, so the column breathes; ring 5's under its top, in the
    // middle, clear of its own last steps.
    let s = NUMERALS[part_of(f, r)];
    let ink = if ring.mute {
        theme::PILL_EDGE
    } else {
        theme::MID
    };
    let top = ORB_CY - ring_r(r);
    let font = &theme::FONT_LABEL;
    match r.get() as usize {
        n if n == RINGS - 1 => draw::text_center(d, font, s, ORB_CX, top + PART_IN, ink, 0),
        n if n % 2 == 0 => draw::text_right(d, font, s, ORB_CX - PART_GAP, top + PART_DY, ink, 0),
        _ => {
            draw::text(d, font, s, ORB_CX + PART_GAP + 1, top + PART_DY, ink);
        }
    }
    for i in 0..n {
        let (x, y) = orb_xy(i as f32 / n as f32, radius);
        if !mask.is_hit(i) {
            draw::dot(d, x, y, 1, rest);
            continue;
        }
        let under = now == Some(i) && !ring.mute;
        // A flash grows the dot by up to 2 px, fading with it.
        let grow = if under { (2 * flash + 127) / 255 } else { 0 };
        let c = if under { theme::INK } else { hit };
        draw::dot(d, x, y, 2 + grow, c);
        if accented.is_hit(i) {
            draw::ring(d, x, y, 4, accent, 1);
        }
    }
}
