// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the flasher paints over the handoff's install screen: the bar, a
//! dim track filled as the run goes; on failure, the bar red and the DON'T
//! POWER OFF lines blanked, for powering off is then the way out. Pure: the
//! shell only fills rectangles.

use chimera_image::flasher::{BAR, Band, BarColours, PanelRgb565, WARN};

use crate::run::{Bar, PerMille};

/// The panel, as rectangles of one colour.
pub trait Paint {
    fn fill(&mut self, band: Band, colour: PanelRgb565);
}

pub struct Screen<P: Paint> {
    paint: P,
    colours: BarColours,
    /// Columns filled; `None` until the track is painted.
    drawn: Option<u16>,
}

impl<P: Paint> Screen<P> {
    pub fn new(paint: P, colours: BarColours) -> Self {
        Screen {
            paint,
            colours,
            drawn: None,
        }
    }

    pub fn paint(&self) -> &P {
        &self.paint
    }

    /// Columns `from..to` of the bar.
    fn columns(&mut self, from: u16, to: u16, colour: PanelRgb565) {
        if to > from {
            let band = Band {
                x: BAR.x + from,
                width: to - from,
                ..BAR
            };
            self.paint.fill(band, colour);
        }
    }
}

impl<P: Paint> Bar for Screen<P> {
    fn progress(&mut self, done: PerMille) {
        let drawn = match self.drawn {
            Some(drawn) => drawn,
            None => {
                self.columns(0, BAR.width, self.colours.track);
                0
            }
        };
        let to = u32::from(BAR.width) * u32::from(done.get()) / 1000;
        // At most the width: `done` is at most 1000.
        let to = u16::try_from(to).unwrap_or(BAR.width);
        self.columns(drawn, to, self.colours.fill);
        self.drawn = Some(to.max(drawn));
    }

    fn failed(&mut self) {
        self.paint.fill(WARN, self.colours.bg);
        self.columns(0, BAR.width, self.colours.alert);
    }
}
