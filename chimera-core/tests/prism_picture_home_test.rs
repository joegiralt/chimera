// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! HOME's two glyphs (PRISM glyph review, stage 1): TONE, WAVE and LEVEL
//! focused draw MIX, the palette's faders on one dB scale; LOW, HIGH and
//! PAN draw KEYS, each tone's keys a bar over the keyboard. Each knob
//! moves something you can see. And AMP takes HOME's ALL line.

use std::collections::HashMap;

use chimera_core::addr::Tone;
use chimera_core::dsp::prism::params::{ModParams, ToneParams, Wave};
use chimera_core::ui::prism::ToneSel;
use chimera_core::ui::prism::colour::ink;
use chimera_core::ui::prism::picture::common::{Level, lit};
use chimera_core::ui::prism::picture::{
    PictureCtx, Plot, PrismPicture, RefNote, ToneLook, amp, home, plot,
};
use chimera_core::ui::tape_strip::Paint;
use chimera_core::ui::theme;
use embedded_graphics::pixelcolor::Rgb565;

/// HOME's cells.
const WAVE: usize = 1;
const LEVEL: usize = 2;
const LOW: usize = 3;
const HIGH: usize = 4;
const PAN: usize = 5;

/// A picture's pixels, each rect painted over the last, and its words.
#[derive(Default)]
struct Canvas {
    pixels: HashMap<(i32, i32), Rgb565>,
    words: Vec<(String, i32, i32)>,
}

impl Paint for Canvas {
    fn rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: Rgb565) {
        for row in y..y + height {
            for column in x..x + width {
                self.pixels.insert((column, row), color);
            }
        }
    }

    fn line(&mut self, _: i32, _: i32, _: i32, _: i32, _: Rgb565) {}

    fn label(&mut self, text: &str, x: i32, y: i32, _: Rgb565) {
        self.words.push((text.to_owned(), x, y));
    }
}

impl Canvas {
    fn at(&self, x: i32, y: i32) -> Rgb565 {
        self.pixels.get(&(x, y)).copied().unwrap_or(theme::BG)
    }

    fn count(&self, color: Rgb565) -> usize {
        self.pixels
            .values()
            .filter(|&&pixel| pixel == color)
            .count()
    }

    fn says(&self, text: &str) -> bool {
        self.words.iter().any(|(word, _, _)| word == text)
    }

    /// The columns where this canvas and `other` differ on row `y`.
    fn differs_on(&self, other: &Canvas, y: i32, band: Plot) -> Vec<i32> {
        (band.left..band.right())
            .filter(|&x| self.at(x, y) != other.at(x, y))
            .collect()
    }
}

fn off() -> ToneLook {
    ToneLook {
        on: false,
        tone: ToneParams::DEFAULT,
        mods: ModParams::DEFAULT,
    }
}

fn tone(set: impl FnOnce(&mut ToneParams)) -> ToneLook {
    let mut tone = ToneParams {
        on: true,
        ..ToneParams::DEFAULT
    };
    set(&mut tone);
    ToneLook {
        on: true,
        tone,
        mods: ModParams::DEFAULT,
    }
}

fn draw_home(tones: [ToneLook; 4], sel: ToneSel, focus: usize) -> Canvas {
    let ctx = PictureCtx {
        tones,
        sel,
        focus,
        reference: RefNote::C4,
        picture: PrismPicture::Home,
    };
    let mut canvas = Canvas::default();
    home::draw(&mut canvas, plot(true), &ctx, &[0.0; 6]);
    canvas
}

/// The first wave code whose source is a strike, and the first that is not.
fn strike_and_loop() -> (Wave, Wave) {
    let waves: Vec<Wave> = (0..=25).filter_map(Wave::from_code).collect();
    let strike = *waves
        .iter()
        .find(|wave| wave.is_strike())
        .expect("a strike");
    let looped = *waves.iter().find(|wave| !wave.is_strike()).expect("a loop");
    (strike, looped)
}

#[test]
fn mix_level_moves_its_fader() {
    let a_ink = ink(Tone::A);
    let lit_pixels = |level: u8| {
        let tones = [tone(|tone| tone.level = level), off(), off(), off()];
        draw_home(tones, ToneSel::One(Tone::A), LEVEL).count(a_ink)
    };
    let (high, mid, low) = (lit_pixels(127), lit_pixels(90), lit_pixels(50));
    assert!(
        high > mid && mid > low,
        "A's fader grows with LEVEL: {low} < {mid} < {high} px"
    );
}

#[test]
fn mix_names_each_wave_and_its_role() {
    let (strike, looped) = strike_and_loop();
    let canvas = draw_home(
        [
            tone(|tone| tone.wave = strike),
            tone(|tone| tone.wave = looped),
            off(),
            off(),
        ],
        ToneSel::One(Tone::A),
        WAVE,
    );
    assert!(canvas.says(strike.ident()), "names A's wave");
    assert!(canvas.says(looped.ident()), "names B's wave");
    assert!(canvas.says("STRIKE"), "A strikes");
    assert!(canvas.says("LOOP"), "B loops");
}

#[test]
fn mix_on_all_outlines_every_fader() {
    let tones = [tone(|tone| tone.level = 100); 4];
    let picked = draw_home(tones, ToneSel::One(Tone::A), LEVEL);
    let all = draw_home(tones, ToneSel::All, LEVEL);
    for at in Tone::ALL {
        assert!(
            all.count(ink(at)) < picked.count(ink(Tone::A)),
            "on ALL {at:?}'s fader is an outline, fewer px than A's filled one"
        );
        assert!(all.count(ink(at)) > 0, "{at:?} drawn in its ink");
    }
}

/// A bar on `canvas`: the row with the most of `color`, and
/// its first and last column there.
fn bar(canvas: &Canvas, color: Rgb565) -> (i32, i32, i32) {
    let mut rows: HashMap<i32, Vec<i32>> = HashMap::new();
    for (&(x, y), &pixel) in &canvas.pixels {
        if pixel == color {
            rows.entry(y).or_default().push(x);
        }
    }
    let (row, columns) = rows
        .into_iter()
        .max_by_key(|(row, columns)| (columns.len(), -row))
        .expect("a bar in the tone's ink");
    let first = *columns.iter().min().unwrap();
    let last = *columns.iter().max().unwrap();
    (row, first, last)
}

#[test]
fn keys_bars_span_low_to_high() {
    let range = |low: u8, high: u8| tone(move |tone| (tone.low, tone.high) = (low, high));
    let canvas = draw_home(
        [range(0, 127), range(0, 63), range(64, 127), range(30, 90)],
        ToneSel::All,
        PAN,
    );
    let [tone_a, tone_b, tone_c, tone_d] = Tone::ALL.map(|at| bar(&canvas, ink(at)));
    assert!(
        tone_a.0 < tone_b.0 && tone_b.0 < tone_c.0 && tone_c.0 < tone_d.0,
        "A to D stacked top down: rows {} {} {} {}",
        tone_a.0,
        tone_b.0,
        tone_c.0,
        tone_d.0
    );
    assert_eq!(tone_b.1, tone_a.1, "B starts at key 0 as A does");
    assert_eq!(tone_c.2, tone_a.2, "C ends at key 127 as A does");
    assert_eq!(tone_c.1, tone_b.2 + 1, "B's 63 and C's 64 meet");
    let middle = (tone_a.1 + tone_a.2) / 2;
    assert!((tone_b.2 - middle).abs() <= 1, "B ends mid keyboard");
    let key = |key: i32| tone_a.1 + key * (tone_a.2 + 1 - tone_a.1) / 128;
    assert!((tone_d.1 - key(30)).abs() <= 1, "D starts at key 30");
    assert!((tone_d.2 + 1 - key(91)).abs() <= 1, "D ends at key 90");
}

#[test]
fn keys_low_and_high_move_the_bar() {
    let at = |low: u8, high: u8| {
        let canvas = draw_home(
            [
                tone(|tone| (tone.low, tone.high) = (low, high)),
                off(),
                off(),
                off(),
            ],
            ToneSel::One(Tone::A),
            PAN,
        );
        bar(&canvas, ink(Tone::A))
    };
    let narrow = at(48, 72);
    assert!(at(24, 72).1 < narrow.1, "LOW 24 starts left of LOW 48");
    assert!(at(48, 96).2 > narrow.2, "HIGH 96 ends right of HIGH 72");
}

#[test]
fn keys_off_tone_is_dotted() {
    let canvas = draw_home(
        [tone(|_| {}), off(), off(), off()],
        ToneSel::One(Tone::A),
        PAN,
    );
    assert!(canvas.says("OFF"), "an off tone says OFF");
    for at in [Tone::B, Tone::C, Tone::D] {
        let inked = canvas
            .pixels
            .values()
            .filter(|&&pixel| pixel == ink(at) || pixel == lit(ink(at), Level::Line))
            .count();
        assert_eq!(inked, 0, "{at:?} is off: no bar in its ink");
    }
    let dotted = (0..320).any(|y| {
        let dots: Vec<i32> = (0..240)
            .filter(|&x| canvas.pixels.get(&(x, y)) == Some(&theme::MID))
            .collect();
        dots.len() > 40
            && dots
                .windows(2)
                .filter(|pair| pair[1] - pair[0] == 1)
                .count()
                <= 1
    });
    assert!(dotted, "the off rows are dotted outlines");
}

#[test]
fn keys_light_the_focused_edge() {
    let tones = [
        tone(|tone| (tone.low, tone.high) = (36, 96)),
        off(),
        off(),
        off(),
    ];
    let draw = |focus: usize| draw_home(tones, ToneSel::One(Tone::A), focus);
    let (low, high, pan) = (draw(LOW), draw(HIGH), draw(PAN));
    let (_, first, last) = bar(&pan, ink(Tone::A));
    let lit_columns = |canvas: &Canvas| {
        let mut columns: Vec<i32> = canvas
            .pixels
            .iter()
            .filter(|(_, color)| **color == theme::INK)
            .map(|((x, _), _)| *x)
            .collect();
        columns.sort_unstable();
        columns.dedup();
        columns
    };
    assert!(lit_columns(&pan).is_empty(), "PAN lights no edge");
    let at_low = lit_columns(&low);
    let at_high = lit_columns(&high);
    assert!(
        at_low.contains(&first) && at_low.iter().all(|&x| x - first <= 1),
        "LOW lights the bar's left edge, {first}: {at_low:?}"
    );
    assert!(
        at_high.contains(&last) && at_high.iter().all(|&x| last - x <= 1),
        "HIGH lights the bar's right edge, {last}: {at_high:?}"
    );
    assert!(low.says("C2"), "LOW names its note");
    assert!(high.says("C7"), "HIGH names its note");
}

#[test]
fn keys_pan_is_a_place() {
    let band = plot(true);
    let at = |pan: i8| {
        draw_home(
            [tone(|tone| tone.pan = pan), off(), off(), off()],
            ToneSel::One(Tone::A),
            PAN,
        )
    };
    let (left, right) = (at(-64), at(63));
    let mut moved = 0;
    for y in band.top..band.bottom() {
        moved += left.differs_on(&right, y, band).len();
    }
    assert!(moved > 0, "PAN moves its mark");
    // The cap: tone A's full ink, further right panned right.
    let mean_x = |canvas: &Canvas| {
        let xs: Vec<i32> = canvas
            .pixels
            .iter()
            .filter(|(_, color)| **color == ink(Tone::A))
            .map(|((x, _), _)| *x)
            .collect();
        xs.iter().sum::<i32>() / i32::try_from(xs.len().max(1)).unwrap()
    };
    assert!(mean_x(&right) > mean_x(&left), "R sits right of L");
}

#[test]
fn home_glyph_follows_the_focused_cell() {
    let tones = [tone(|_| {}), tone(|_| {}), off(), off()];
    for focus in [0, WAVE, LEVEL] {
        let mix = draw_home(tones, ToneSel::One(Tone::A), focus);
        assert!(mix.says("LOOP"), "focus {focus} is MIX");
    }
    for focus in [LOW, HIGH, PAN] {
        let keys = draw_home(tones, ToneSel::One(Tone::A), focus);
        assert!(!keys.says("LOOP"), "focus {focus} is KEYS");
        assert!(keys.says("C4"), "KEYS marks C4 at focus {focus}");
    }
}

#[test]
fn amp_draws_the_all_line() {
    let tones = [tone(|_| {}), tone(|_| {}), off(), off()];
    let ctx = PictureCtx {
        tones,
        sel: ToneSel::One(Tone::A),
        focus: 0,
        reference: RefNote::C4,
        picture: PrismPicture::Amp,
    };
    let mut canvas = Canvas::default();
    amp::draw(&mut canvas, plot(false), &ctx, &[0.0; 6]);
    assert!(canvas.says("ALL"), "AMP tags the layered note");
}
