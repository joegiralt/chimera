// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The tone pages' words: TONE's letters and the band's hints.

use super::ToneSel;
use crate::ui::hint::{Gesture, Hint};
use crate::ui::view::SlotCtx;

/// A tone page's cells: MIX + MINUS / PLUS steps the tone.
pub const TONE_HINT: Hint = &[Gesture("MIX + -/+", "TONE")];

/// A tone page's cells on ALL: the knob moves every tone that is on.
pub const ALL_HINT: Hint = &[Gesture("MIX + -/+", "TONE"), Gesture("", "ALL TONES MOVE")];

/// TONE's words, A–D then ALL (`ToneSel::index`'s order).
pub static TONE_NAMES: [&str; 5] = ["A", "B", "C", "D", "ALL"];

/// The band's hint on a tone page's cell under `ctx`.
pub fn band(ctx: &SlotCtx) -> Hint {
    match ctx.prism.sel {
        ToneSel::All => ALL_HINT,
        ToneSel::One(_) => TONE_HINT,
    }
}
