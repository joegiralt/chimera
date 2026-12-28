// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! HOME's two pictures, keyed by the focused cell (PRISM glyph review):
//! TONE, WAVE and LEVEL draw MIX, the JD-800 palette's faders on one dB
//! scale (`mix`); LOW, HIGH and PAN draw KEYS, the note's light split by
//! the prism onto the keyboard (`keys`). The tones in time are AMP's.

use super::filter::cut;
use super::{PictureCtx, Plot};
use super::{keys, mix};
use crate::ui::tape_strip::Paint;

/// The pictures' words, end to end: bank 2's (a literal is bank 1's).
static TEXT: [u8; 15] = *b"STRIKELOOPPANDB";

pub(super) static STRIKE: &str = cut(&TEXT, 0, 6);
pub(super) static LOOP: &str = cut(&TEXT, 6, 4);
pub(super) static PAN: &str = cut(&TEXT, 10, 3);
pub(super) static DB: &str = cut(&TEXT, 13, 2);

/// The first row below a tall page's status line: its hint (`MIX + -/+
/// TONE · …`) is drawn over the band's top left, y 28–42.
const BELOW_HINT: i32 = 43;

/// The part of `band` a picture draws in: a tall band below the status
/// line's hint, so the hint reads clean.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn body(band: Plot) -> Plot {
    if band.tall() && band.top < BELOW_HINT {
        Plot {
            top: BELOW_HINT,
            height: band.bottom() - BELOW_HINT,
            ..band
        }
    } else {
        band
    }
}

/// HOME's glyph for the focused cell: its first three cells are the
/// mix, its last three the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Glyph {
    Mix(mix::Focus),
    Keys(keys::Focus),
}

impl Glyph {
    /// The glyph for cell `focus`, 0–5 in knob order.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn of(focus: usize) -> Glyph {
        match focus {
            1 => Glyph::Mix(mix::Focus::Wave),
            2 => Glyph::Mix(mix::Focus::Level),
            3 => Glyph::Keys(keys::Focus::Low),
            4 => Glyph::Keys(keys::Focus::High),
            5 => Glyph::Keys(keys::Focus::Pan),
            _ => Glyph::Mix(mix::Focus::Tone),
        }
    }
}

/// A tone's place in the mix: one that strikes and gives its tone back,
/// or one that holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    Strike,
    Loop,
}

impl Role {
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub(super) fn of(wave: crate::dsp::prism::params::Wave) -> Role {
        if wave.is_strike() {
            Role::Strike
        } else {
            Role::Loop
        }
    }

    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub(super) fn word(self) -> &'static str {
        match self {
            Role::Strike => STRIKE,
            Role::Loop => LOOP,
        }
    }
}

/// HOME's picture of `ctx` in `band`, onto `on`: MIX or KEYS, as the
/// focused cell asks.
/// Out of line, in its own section: inlined into `band`'s caller, the
/// machine outliner would share its calls from bank 1 (ADR 0175).
#[inline(never)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn draw(on: &mut dyn Paint, band: Plot, ctx: &PictureCtx, _anim: &[f32; 6]) {
    let band = body(band);
    match Glyph::of(ctx.focus) {
        Glyph::Mix(focus) => mix::draw(on, band, ctx, focus),
        Glyph::Keys(focus) => keys::draw(on, band, ctx, focus),
    }
}
