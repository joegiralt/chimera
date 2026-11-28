// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

use super::OrbitFrame;
use super::ring_page::BAND_W;
use crate::orbit::scene::SceneIdx;
use crate::ui::draw;
use crate::ui::fmt::FmtBuf;
use crate::ui::theme::{self, VIZ_LEFT, VIZ_RIGHT};

/// SCN's slots: two rows of four in the band.
const SLOT_COLS: i32 = 4;
const SLOT_GAP: i32 = 4;
const SLOT_TOP: i32 = theme::VIZ_BAND_TOP + 4;
const SLOT_H: i32 = 28;
const SLOT_W: i32 = (VIZ_RIGHT - VIZ_LEFT - SLOT_GAP * (SLOT_COLS - 1)) / SLOT_COLS;
const _: () = assert!(SLOT_TOP + 2 * SLOT_H + SLOT_GAP <= theme::VIZ_BAND_BOTTOM);

/// How far through its loop the playing scene is, 0..1, while it runs, by
/// the runner's own BARS: CHRD's loop dot, and how full a queued slot is.
pub(super) fn loop_done(f: &OrbitFrame) -> Option<f32> {
    let st = &f.ui.status;
    let bars = st.bars.get() as u32;
    let into = (st.pos.bar % bars) as f32 + st.pos.phase.turns();
    st.running.then_some(into / bars as f32)
}

/// A queued slot's fill, in pixels, `done` of the way through the loop.
pub(super) fn fill_w(done: f32) -> i32 {
    ((SLOT_W - 4) as f32 * done) as i32
}

/// SCN: the eight slots, a saved one filled and a neutral one an outline,
/// the playing one ringed, a queued one filling as the loop runs out, and
/// SAVE's slot dotted.
pub fn scenes<D>(d: &mut D, f: &OrbitFrame)
where
    D: DrawTarget<Color = Rgb565>,
{
    let song = f.song;
    let save = f.ui.save_slot(song);
    let saved_slots = song.saved();
    for n in SceneIdx::ALL {
        let i = n.get() as i32;
        let x = VIZ_LEFT + (i % SLOT_COLS) * (SLOT_W + SLOT_GAP);
        let y = SLOT_TOP + (i / SLOT_COLS) * (SLOT_H + SLOT_GAP);
        let saved = saved_slots.contains(n);
        if saved {
            draw::round_rect(d, x, y, SLOT_W, SLOT_H, 5, theme::ACCENT_SOFT);
        } else {
            draw::round_outline(d, x, y, SLOT_W, SLOT_H, 5, theme::PILL_EDGE);
        }
        if song.queued() == Some(n) {
            let w = fill_w(loop_done(f).unwrap_or(0.0));
            draw::fill_rect(d, x + 2, y + 2, w, SLOT_H - 4, theme::ACCENT);
        }
        if song.current() == n {
            draw::round_outline(d, x, y, SLOT_W, SLOT_H, 5, theme::ACCENT);
            draw::round_outline(d, x + 1, y + 1, SLOT_W - 2, SLOT_H - 2, 4, theme::ACCENT);
        }
        let ink = if saved || song.queued() == Some(n) {
            theme::INK
        } else {
            theme::MID
        };
        let b = FmtBuf::of(format_args!("{}", i + 1));
        draw::text_center(
            d,
            &theme::FONT_VALUE,
            b.as_str(),
            x + SLOT_W / 2,
            y + 18,
            ink,
            0,
        );
        if save == n {
            draw::dot(d, x + SLOT_W - 8, y + SLOT_H - 8, 2, theme::INK2);
        }
    }
}

/// Where the clock is along the loop's line, while it runs.
pub(super) fn loop_x(f: &OrbitFrame) -> Option<i32> {
    loop_done(f).map(|d| VIZ_LEFT + (BAND_W * d) as i32)
}
