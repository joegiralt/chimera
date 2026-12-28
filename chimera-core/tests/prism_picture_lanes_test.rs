// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! L1's and L2's lane words (`P +10 CT`, `F +1.20 OCT`, `A +12%`) stand
//! clear of their traces: at every depth a lane can hold, no word's box
//! shares a pixel with the light the picture paints.

use chimera_core::addr::Tone;
use chimera_core::dsp::prism::lfo::LfoShape;
use chimera_core::dsp::prism::params::{ModParams, ToneLfo, ToneParams};
use chimera_core::ui::prism::ToneSel;
use chimera_core::ui::prism::picture::common::label_width;
use chimera_core::ui::prism::picture::{
    LfoPick, PictureCtx, PrismPicture, RefNote, ToneLook, lfo, plot,
};
use chimera_core::ui::tape_strip::Paint;
use chimera_core::ui::theme;
use embedded_graphics::pixelcolor::Rgb565;

/// The label face's rows above its baseline.
const LABEL_RISE: i32 = 7;

/// A box, `x` and `y` inclusive ranges.
#[derive(Clone, Copy, Debug)]
struct Box {
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
}

impl Box {
    fn touches(self, other: Box) -> bool {
        self.left <= other.right
            && other.left <= self.right
            && self.top <= other.bottom
            && other.top <= self.bottom
    }
}

/// What a picture paints: its light (cleared boxes left out) and its
/// words.
#[derive(Default)]
struct Painted {
    light: Vec<Box>,
    words: Vec<(String, Box)>,
}

impl Paint for Painted {
    fn rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: Rgb565) {
        if width > 0 && height > 0 && color != theme::BG {
            self.light.push(Box {
                left: x,
                right: x + width - 1,
                top: y,
                bottom: y + height - 1,
            });
        }
    }

    fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, _: Rgb565) {
        self.light.push(Box {
            left: x0.min(x1),
            right: x0.max(x1),
            top: y0.min(y1),
            bottom: y0.max(y1),
        });
    }

    fn label(&mut self, text: &str, x: i32, y: i32, _: Rgb565) {
        let width = label_width(text);
        self.words.push((
            text.to_owned(),
            Box {
                left: x,
                right: x + width - 1,
                top: y - LABEL_RISE,
                bottom: y,
            },
        ));
    }
}

/// Tone A with both LFOs moving all three lanes by `depth`.
fn moving(depth: i8) -> ToneLook {
    let lfo = ToneLfo {
        shape: LfoShape::Tri,
        rate: 93,
        pitch: depth,
        filter: depth,
        amp: depth,
        ..ToneLfo::DEFAULT
    };
    ToneLook {
        on: true,
        tone: ToneParams {
            on: true,
            ..ToneParams::DEFAULT
        },
        mods: ModParams {
            lfos: [lfo; 2],
            ..ModParams::DEFAULT
        },
    }
}

#[test]
fn lane_words_never_touch_the_traces() {
    let band = plot(false);
    let mut clashes = Vec::new();
    for depth in i8::MIN..=i8::MAX {
        for pick in [LfoPick::L1, LfoPick::L2] {
            for focus in 0..6 {
                let ctx = PictureCtx {
                    tones: [moving(depth); 4],
                    sel: ToneSel::One(Tone::A),
                    focus,
                    reference: RefNote::C4,
                    picture: PrismPicture::Lfo(pick),
                };
                let mut painted = Painted::default();
                lfo::draw(&mut painted, band, &ctx, &[0.0; 6], pick);
                let lanes = painted
                    .words
                    .iter()
                    .filter(|(text, _)| matches!(text.split(' ').next(), Some("P" | "F" | "A")));
                for (text, word) in lanes {
                    if let Some(light) = painted.light.iter().find(|light| light.touches(*word)) {
                        clashes.push(format!(
                            "{pick:?} focus {focus}: {text:?} {word:?} on {light:?}"
                        ));
                    }
                }
            }
        }
    }
    clashes.dedup_by(|later, earlier| later.split(':').nth(1) == earlier.split(':').nth(1));
    assert!(
        clashes.is_empty(),
        "{} lane words run into the light, first: {:#?}",
        clashes.len(),
        clashes.iter().take(8).collect::<Vec<_>>()
    );
}
