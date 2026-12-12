// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A gauge alone, as the editor shows a module's glyph: the firmware's own
//! `draw_gauge` on a cleared screen, no value, label or hint beside it,
//! and the box the firmware lays it out in (`components::glyph_box`).

use crate::{Fb, Mirror, PageNo, Rect, SCOPE, Shown};
use chimera_core::ui::animation::UiTick;
use chimera_core::ui::components::{draw_gauge, glyph_box};
use chimera_core::ui::glyph::Gauge;
use chimera_core::ui::theme;
use embedded_graphics_core::pixelcolor::raw::{RawData, RawU16};

/// A page's focused cell as a glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// The Sound doesn't show the page.
    NotShown,
    /// The cell has no gauge: nothing drawn.
    NoGauge,
    /// The gauge drawn alone, in its box.
    Drawn(Rect),
}

/// `gauge`'s box as the firmware lays it out; `None`: no gauge.
pub fn gauge_box(gauge: &Gauge) -> Option<Rect> {
    let (left, top, width, height) = glyph_box(gauge)?;
    Some(Rect::span(left, top, left + width, top + height))
}

impl Mirror {
    /// Page `page`'s focused cell's gauge, shown as `how` says, as the focus
    /// band would draw it (before it fits the gauge to the value).
    /// `None` as `show`'s.
    pub fn gauge(&mut self, page: PageNo, how: Shown) -> Option<Gauge> {
        self.show(page, how)?;
        self.ui.update(UiTick::for_test());
        self.ui.frame_for_test(how.frame);
        Some(self.ui.focus_gauge_for_test(&SCOPE))
    }

    /// Page `page`'s focused gauge alone on the page's ground, where the unit
    /// draws it at NORMAL (the editor's size), in the unit's colours.
    pub fn glyph(&mut self, page: PageNo, how: Shown, fb: &mut Fb) -> Glyph {
        let Some(gauge) = self.gauge(page, how) else {
            return Glyph::NotShown;
        };
        fb.0.fill(RawU16::from(theme::BG).into_inner());
        draw_gauge(fb, gauge, theme::TextSize::Normal);
        self.paint(fb);
        gauge_box(&gauge).map_or(Glyph::NoGauge, Glyph::Drawn)
    }
}
