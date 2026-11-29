// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The install screen as the self-update's flasher meets it (ADR 0344):
//! its bar's band clear, and the DON'T POWER OFF warning inside the band
//! the flasher blanks when the write fails, the version line outside it.

use chimera_core::ui::{installing, theme};
use chimera_hal::ChimeraDisplay;
use chimera_image::flasher::{BAR, Band, WARN};
use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::prelude::*;

const WIDTH: usize = 240;
const HEIGHT: usize = 320;

struct Screen(Vec<Rgb565>);

impl OriginDimensions for Screen {
    fn size(&self) -> Size {
        Size::new(WIDTH as u32, HEIGHT as u32)
    }
}

impl DrawTarget for Screen {
    type Color = Rgb565;
    type Error = core::convert::Infallible;

    fn draw_iter<I: IntoIterator<Item = Pixel<Rgb565>>>(
        &mut self,
        pixels: I,
    ) -> Result<(), Self::Error> {
        for Pixel(at, colour) in pixels {
            if (0..WIDTH as i32).contains(&at.x) && (0..HEIGHT as i32).contains(&at.y) {
                self.0[at.y as usize * WIDTH + at.x as usize] = colour;
            }
        }
        Ok(())
    }
}

impl ChimeraDisplay for Screen {
    fn flush(&mut self) {}
    fn flush_region(&mut self, _: u16, _: u16) {}
    fn pixel_buffer(&mut self) -> &mut [u16] {
        unimplemented!("drawn through DrawTarget only")
    }
}

/// The rows holding a pixel of `colour`.
fn rows(screen: &Screen, colour: Rgb565) -> Vec<u16> {
    (0..HEIGHT)
        .filter(|row| screen.0[row * WIDTH..(row + 1) * WIDTH].contains(&colour))
        .map(|row| row as u16)
        .collect()
}

fn inside(band: Band, row: u16) -> bool {
    (band.y..band.y + band.height).contains(&row)
}

#[test]
fn the_warning_lies_in_the_band_the_flasher_blanks_and_the_bar_is_clear() {
    for version in ["", "0.4.1 1a2b3c4d", "0.4.1-rc2 a-very-long-build-name"] {
        let mut screen = Screen(vec![Rgb565::new(1, 2, 3); WIDTH * HEIGHT]);
        installing::draw(&mut screen, version);
        let warn = rows(&screen, theme::WARN);
        let ink = rows(&screen, theme::INK);
        assert!(!warn.is_empty() && !ink.is_empty());
        assert!(
            warn.iter().all(|&row| inside(WARN, row)),
            "{version:?}: {warn:?}"
        );
        assert!(
            ink.iter().all(|&row| !inside(WARN, row)),
            "{version:?}: {ink:?}"
        );
        for row in BAR.y..BAR.y + BAR.height {
            let line = &screen.0[usize::from(row) * WIDTH..usize::from(row + 1) * WIDTH];
            assert!(
                line.iter().all(|&px| px == theme::BG),
                "{version:?}: row {row}"
            );
        }
    }
}
