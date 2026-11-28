// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the flasher paints (ADR 0344): the bar's track then its fill, and
//! on failure the warning blanked and the bar red.

use chimera_flasher::screen::{Paint, Screen};
use chimera_flasher::{Bar, PerMille};
use chimera_image::flasher::{BAR, Band, BarColours, PanelRgb565, WARN};

#[derive(Default)]
struct Fills(Vec<(Band, PanelRgb565)>);

impl Paint for Fills {
    fn fill(&mut self, band: Band, colour: PanelRgb565) {
        self.0.push((band, colour));
    }
}

const COLOURS: BarColours = BarColours {
    track: PanelRgb565(1),
    fill: PanelRgb565(2),
    alert: PanelRgb565(3),
    bg: PanelRgb565(4),
};

fn per_mille(value: u16) -> PerMille {
    PerMille::new(value).expect("at most 1000")
}

#[test]
fn the_bar_paints_its_track_then_fills_without_going_back() {
    let mut screen = Screen::new(Fills::default(), COLOURS);
    screen.progress(PerMille::ZERO);
    screen.progress(per_mille(500));
    screen.progress(per_mille(400));
    screen.progress(PerMille::ALL);
    let fills = &screen.paint().0;
    assert_eq!(fills[0], (BAR, COLOURS.track));
    let filled: u16 = fills[1..]
        .iter()
        .inspect(|(band, colour)| {
            assert_eq!(*colour, COLOURS.fill);
            assert_eq!((band.y, band.height), (BAR.y, BAR.height));
        })
        .map(|(band, _)| band.width)
        .sum();
    assert_eq!(filled, BAR.width, "each column filled once");
    assert!(PerMille::new(1001).is_none());
}

#[test]
fn a_failure_blanks_dont_power_off_and_turns_the_bar_red() {
    let mut screen = Screen::new(Fills::default(), COLOURS);
    screen.progress(per_mille(300));
    let before = screen.paint().0.len();
    screen.failed();
    assert_eq!(
        screen.paint().0[before..],
        [(WARN, COLOURS.bg), (BAR, COLOURS.alert)]
    );
    assert!(
        WARN.y + WARN.height <= BAR.y,
        "the blank leaves the bar alone"
    );
}
