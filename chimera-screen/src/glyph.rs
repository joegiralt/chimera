// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A gauge alone, as the editor shows a module's glyph: the firmware's own
//! `draw_gauge` on a cleared screen, no value, label or hint beside it,
//! and the box the firmware lays it out in. The box is the layout's, never
//! the ink's, so the editor can centre it and the glyph holds its place
//! whatever its value or frame.

use crate::{Fb, Mirror, PageNo, Rect, SCOPE, Shown};
use chimera_core::ui::animation::UiTick;
use chimera_core::ui::components::{draw_gauge, gauge_left, gauge_rect};
use chimera_core::ui::glyph::Gauge;
use chimera_core::ui::theme;
use embedded_graphics_core::pixelcolor::raw::{RawData, RawU16};

/// Every still glyph sits on the arc's centre line (STAFF on its own, a
/// little higher); the tallest is the arc's ring, this far above and below.
const HALF_H: i32 = theme::ARC_R + theme::ARC_WIDTH as i32;

/// The box `gauge` takes on the unit's screen, by the firmware's layout:
/// an animated one's own redraw box (`gauge_rect`); a still one from its
/// leftmost column (`gauge_left`) to the right margin it sits flush with
/// (the arc's ring, round its centre, to its own right), the arc's height
/// about its centre line. `None`: no gauge.
pub fn glyph_box(gauge: &Gauge) -> Option<Rect> {
    if let Some((box_x, box_y, width, height)) = gauge_rect(gauge) {
        return Some(Rect::span(box_x, box_y, box_x + width, box_y + height));
    }
    let left = gauge_left(gauge)?;
    let right = if let Gauge::Arc { .. } = gauge {
        2 * theme::ARC_CX - left
    } else {
        theme::SCREEN_W - theme::MARGIN_X
    };
    let centre = if let Gauge::Staff { .. } = gauge {
        theme::STAFF_CY
    } else {
        theme::ARC_CY
    };
    Some(Rect::span(left, centre - HALF_H, right, centre + HALF_H))
}

impl Mirror {
    /// Page `n`'s focused cell's gauge, shown as `how` says, as the focus
    /// band would draw it (before it fits the gauge to the value).
    /// `None` as `show`'s.
    pub fn gauge(&mut self, n: PageNo, how: Shown) -> Option<Gauge> {
        self.show(n, how)?;
        self.ui.update(UiTick::for_test());
        self.ui.frame_for_test(how.frame);
        Some(self.ui.focus_gauge_for_test(&SCOPE))
    }

    /// Page `n`'s focused gauge alone on the page's ground, where the
    /// unit draws it, in the unit's colours, and its box. `None` as
    /// `show`'s; `Some(None)`: the cell has no gauge (nothing drawn).
    pub fn glyph(&mut self, n: PageNo, how: Shown, fb: &mut Fb) -> Option<Option<Rect>> {
        let gauge = self.gauge(n, how)?;
        fb.0.fill(RawU16::from(theme::BG).into_inner());
        draw_gauge(fb, gauge);
        self.paint(fb);
        Some(glyph_box(&gauge))
    }
}
