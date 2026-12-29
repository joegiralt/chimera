// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The pictures' shared helpers (`ui::prism::picture::common`), each
//! against the glyph design's maths.

use chimera_core::addr::Tone;
use chimera_core::ui::prism::ToneSel;
use chimera_core::ui::prism::colour::ink;
use chimera_core::ui::prism::picture::common::{
    Column, DbAxis, DbTrace, HzAxis, Level, Stroke, TimeAxis, ZOOM_STEPS, Zoom, add, bar_seconds,
    db, level_gain, lit, looks, scale_tones, snap,
};
use chimera_core::ui::prism::picture::plot;
use chimera_core::ui::tape_strip::Paint;
use chimera_core::ui::theme;
use embedded_graphics::pixelcolor::Rgb565;

/// The rects a column paints.
#[derive(Default)]
struct Rects(Vec<(i32, i32, i32, i32, Rgb565)>);

impl Paint for Rects {
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: Rgb565) {
        self.0.push((x, y, w, h, color));
    }

    fn line(&mut self, _: i32, _: i32, _: i32, _: i32, _: Rgb565) {}

    fn label(&mut self, _: &str, _: i32, _: i32, _: Rgb565) {}
}

#[test]
fn levels_light_the_ink() {
    let white = Rgb565::new(31, 63, 31);
    assert_eq!(lit(white, Level::Full), white, "full is the ink");
    assert_eq!(lit(white, Level::Line), Rgb565::new(17, 35, 17), "55 %");
    assert_eq!(lit(white, Level::Faint), Rgb565::new(3, 6, 3), "10 %");
    assert!(Level::Glow < Level::Line, "levels order by brightness");
}

#[test]
fn light_adds_and_saturates() {
    let under = Rgb565::new(20, 40, 20);
    assert_eq!(
        add(under, Rgb565::new(5, 10, 5)),
        Rgb565::new(25, 50, 25),
        "adds"
    );
    assert_eq!(
        add(under, Rgb565::new(20, 40, 20)),
        Rgb565::new(31, 63, 31),
        "holds at the top"
    );
}

#[test]
fn a_column_paints_its_runs() {
    let band = plot(true);
    let mut column = Column::new(band, 40);
    let tone = ink(Tone::B);
    column.span((50, 52), tone, Level::Full);
    column.add(51, tone, Level::Full);
    let mut out = Rects::default();
    column.paint(&mut out);
    // Light lands on the background, as the design's does.
    let once = add(theme::BG, tone);
    let twice = add(once, tone);
    assert_eq!(
        out.0,
        vec![
            (40, 50, 1, 1, once),
            (40, 51, 1, 1, twice),
            (40, 52, 1, 1, once)
        ],
        "one rect a run, the background left"
    );
}

#[test]
fn a_stroke_never_breaks() {
    let band = plot(true);
    let mut stroke = Stroke::new(ink(Tone::A), Level::Full);
    let mut first = Column::new(band, 20);
    stroke.at(&mut first, Some(60.0));
    let mut next = Column::new(band, 21);
    stroke.at(&mut next, Some(70.0));
    let mut out = Rects::default();
    next.paint(&mut out);
    assert_eq!(
        out.0,
        vec![(21, 61, 1, 10, add(theme::BG, ink(Tone::A)))],
        "61 to 70 covered"
    );
}

#[test]
fn a_glow_lights_a_pixel_once() {
    let band = plot(true);
    let color = ink(Tone::C);
    let mut stroke = Stroke::new(color, Level::Full).glowing(Level::Glow);
    let mut column = Column::new(band, 30);
    stroke.at(&mut column, Some(80.0));
    let mut out = Rects::default();
    column.paint(&mut out);
    let glow = add(theme::BG, lit(color, Level::Glow));
    assert_eq!(
        out.0,
        vec![
            (30, 79, 1, 1, glow),
            (30, 80, 1, 1, add(theme::BG, color)),
            (30, 81, 1, 1, glow)
        ],
        "the core at full, the glow beside it, never over it"
    );
}

#[test]
fn all_draws_outlines_and_one_tone_leads() {
    let on = [true, true, false, true];
    let all = looks(ToneSel::All, on);
    let drawn: Vec<_> = all.iter().flatten().collect();
    assert_eq!(drawn.len(), 3, "the tones that are on");
    assert!(
        drawn
            .iter()
            .all(|look| look.width == 1 && look.fill.is_none() && look.glow.is_none()),
        "ALL: outlines only"
    );
    let one = looks(ToneSel::One(Tone::B), on);
    let last = one.iter().flatten().last().expect("a look");
    assert!(
        last.picked && last.tone == Tone::B,
        "the picked tone draws last"
    );
    assert!(last.fill.is_some() && last.width == 2, "and filled, 2 px");
    let off = looks(ToneSel::One(Tone::C), on);
    let ray = off
        .iter()
        .flatten()
        .find(|look| look.tone == Tone::C)
        .expect("C");
    assert!(
        ray.dark && ray.color == theme::MID,
        "a picked tone that is off is a dark ray"
    );
    assert_eq!(
        scale_tones(ToneSel::All, on).collect::<Vec<_>>(),
        vec![Tone::A, Tone::B, Tone::D],
        "ALL scales to every tone that is on"
    );
}

#[test]
fn the_window_snaps_with_hysteresis() {
    assert_eq!(ZOOM_STEPS.first().copied(), Some(0.25), "from 0.25 s");
    assert_eq!(ZOOM_STEPS.last().copied(), Some(60.0), "to 60 s");
    assert_eq!(snap(0.3, None), 1, "0.3 s needs the 0.5 s window");
    assert_eq!(snap(0.22, Some(1)), 1, "0.5 s kept above 80 % of 0.25 s");
    assert_eq!(snap(0.15, Some(1)), 0, "below it, back to 0.25 s");
    assert_eq!(snap(0.6, Some(1)), 2, "a need past the window grows it");
    assert_eq!(snap(500.0, None), 7, "60 s at most");
    let zoom = Zoom::new();
    assert_eq!(zoom.window(0.3), 0.5, "first window");
    assert_eq!(zoom.window(0.22), 0.5, "remembered");
}

#[test]
fn time_axes_and_the_scale_bar() {
    let axis = TimeAxis {
        left: 12,
        right: 228,
        window: 2.0,
    };
    assert_eq!(axis.x(1.0), 120.0, "halfway");
    assert_eq!(axis.seconds_at(228), 2.0, "the right edge is the window");
    assert_eq!(bar_seconds(axis), 0.5, "the first bar 22 px long or more");
}

#[test]
fn the_db_axis() {
    assert_eq!(level_gain(127), 1.0, "LEVEL 127 is unity");
    assert!(
        (db(level_gain(90)) - -5.98).abs() < 0.05,
        "gain is (level/127)²"
    );
    let axis = DbAxis {
        top: 32,
        base: 128,
        range: 48.0,
    };
    assert_eq!(axis.y(0.0), 32.0, "0 dB at the top");
    assert_eq!(axis.y(-24.0), 80.0, "-24 dB halfway");
    assert_eq!(axis.y(-90.0), 128.0, "the base holds silence");
    let mut trace = DbTrace::default();
    assert_eq!(
        trace.at(axis, 0.0),
        Some(128.0),
        "before it sounds: on the base"
    );
    assert_eq!(trace.at(axis, 1.0), Some(32.0), "sounding");
    assert_eq!(
        trace.at(axis, 0.0),
        Some(128.0),
        "silent: one column on the base"
    );
    assert_eq!(trace.at(axis, 0.0), None, "then it ends");
}

#[test]
fn the_hz_axis_is_log() {
    let axis = HzAxis { low: 12, high: 228 };
    assert_eq!(axis.at(20.0), 12.0, "20 Hz at the left");
    assert!(
        (axis.at(20_000.0) - 228.0).abs() < 0.01,
        "20 kHz at the right"
    );
    assert!(
        (axis.at(632.5) - 120.0).abs() < 0.1,
        "the middle is the geometric mean"
    );
    assert!((axis.hz(120.0) - 632.5).abs() < 1.0, "and back");
    let up = HzAxis { low: 180, high: 40 };
    assert!(up.at(20_000.0) < up.at(20.0), "a vertical axis runs up");
}
