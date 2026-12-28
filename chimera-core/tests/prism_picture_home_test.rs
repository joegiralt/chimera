// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! HOME's two glyphs (PRISM glyph review, stage 1): TONE, WAVE and LEVEL
//! focused draw MIX, the palette's faders on one dB scale; LOW, HIGH and
//! PAN draw KEYS, the note's light fanned onto the keyboard. Each knob
//! moves something you can see. And AMP takes HOME's ALL line.

use std::collections::HashMap;

use chimera_core::addr::Tone;
use chimera_core::dsp::prism::params::{ModParams, ToneParams, Wave};
use chimera_core::ui::prism::ToneSel;
use chimera_core::ui::prism::colour::ink;
use chimera_core::ui::prism::picture::{
    PictureCtx, Plot, PrismPicture, RefNote, ToneLook, amp, home, plot,
};
use chimera_core::ui::tape_strip::Paint;
use chimera_core::ui::theme;
use embedded_graphics::pixelcolor::{Rgb565, RgbColor};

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

fn brightness(color: Rgb565) -> u32 {
    u32::from(color.r()) * 2 + u32::from(color.g()) + u32::from(color.b()) * 2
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

#[test]
fn keys_low_and_high_move_the_beam_edges() {
    let band = plot(true);
    let dark = draw_home([off(); 4], ToneSel::One(Tone::A), LOW);
    let edges = |low: u8, high: u8, focus: usize| {
        let lit = draw_home(
            [
                tone(|tone| (tone.low, tone.high) = (low, high)),
                off(),
                off(),
                off(),
            ],
            ToneSel::One(Tone::A),
            focus,
        );
        // The keyboard's top row: where the beam lands.
        let row = (band.top..band.bottom())
            .rev()
            .find(|&y| !lit.differs_on(&dark, y, band).is_empty() && y < band.bottom() - 14)
            .expect("the beam lands somewhere");
        let columns = lit.differs_on(&dark, row, band);
        (columns[0], *columns.last().unwrap())
    };
    let (narrow_low, narrow_high) = edges(48, 72, LOW);
    let (wide_low, _) = edges(24, 72, LOW);
    let (_, wide_high) = edges(48, 96, HIGH);
    assert!(wide_low < narrow_low, "LOW 24 lands left of LOW 48");
    assert!(wide_high > narrow_high, "HIGH 96 lands right of HIGH 72");
}

#[test]
fn keys_overlaps_glow_brighter() {
    let band = plot(true);
    let full = |tone: &mut ToneParams| (tone.low, tone.high) = (0, 127);
    let one = draw_home([tone(full), off(), off(), off()], ToneSel::All, LOW);
    let two = draw_home([tone(full), tone(full), off(), off()], ToneSel::All, LOW);
    let x = band.left + band.width / 3;
    let brighter = (band.top..band.bottom())
        .filter(|&y| brightness(two.at(x, y)) > brightness(one.at(x, y)))
        .count();
    assert!(
        brighter > 20,
        "two tones' beams add up: {brighter} rows brighter"
    );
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
