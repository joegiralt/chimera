// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Each tone's colour (the glyph design): A sky blue, B amber, C rose, D
//! violet, `theme::TONE_INKS`. Fixed: they don't follow the theme's
//! ACCENT. A picture lights them at `picture::common::Level`s.

use crate::addr::Tone;
use crate::ui::theme;
use embedded_graphics::pixelcolor::Rgb565;

/// Tone `tone`'s ink: `#58c8f0`, `#e8b04a`, `#e07a8f`, `#a07cf8`.
pub fn ink(tone: Tone) -> Rgb565 {
    theme::TONE_INKS
        .get(tone.index())
        .copied()
        .unwrap_or(theme::INK)
}
