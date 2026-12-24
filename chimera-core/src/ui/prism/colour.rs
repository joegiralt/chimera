// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Each tone's colour, as the mockups draw them: A teal, B amber, C rose,
//! D violet. Fixed: they don't follow the theme's ACCENT.

use crate::addr::Tone;
use crate::ui::theme;
use embedded_graphics::pixelcolor::{Rgb565, RgbColor};

/// Tone `tone`'s ink: `#6fd0c4`, `#e8b04a`, `#e07a8f`, `#9a8fe0`.
pub const fn ink(tone: Tone) -> Rgb565 {
    match tone {
        Tone::A => Rgb565::new(13, 52, 24),
        Tone::B => Rgb565::new(29, 44, 9),
        Tone::C => Rgb565::new(28, 30, 17),
        Tone::D => Rgb565::new(19, 35, 28),
    }
}

/// A fifth of the way from `lo` to `hi`, rounded.
fn fifth(lo: u8, hi: u8) -> u8 {
    let mixed = (4 * u16::from(lo) + u16::from(hi) + 2) / 5;
    u8::try_from(mixed).unwrap_or(u8::MAX)
}

/// Tone `tone`'s fill: its ink at 20 % over the background (the mockups'
/// `33` alpha).
pub fn fill(tone: Tone) -> Rgb565 {
    let (bg, full) = (theme::BG, ink(tone));
    Rgb565::new(
        fifth(bg.r(), full.r()),
        fifth(bg.g(), full.g()),
        fifth(bg.b(), full.b()),
    )
}
