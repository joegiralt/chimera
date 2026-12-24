// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The tone pages' words: TONE's letters and the band's hints. Their
//! text and gestures are this module's own statics, bank 2's: as
//! literals they would land in bank 1's rodata.

use super::ToneSel;
use crate::addr::Tone;
use crate::ui::hint::{Gesture, Hint};
use crate::ui::view::SlotCtx;

/// Every hint's words end to end, then `COPIES A TO A` … `D TO D`.
static TEXT: [u8; 265] = *b"MIX + -/+TONEHOLDCOPIESALL TONES MOVELET GO OF MIXCANCELSCOPIES A TO ACOPIES A TO BCOPIES A TO CCOPIES A TO DCOPIES B TO ACOPIES B TO BCOPIES B TO CCOPIES B TO DCOPIES C TO ACOPIES C TO BCOPIES C TO CCOPIES C TO DCOPIES D TO ACOPIES D TO BCOPIES D TO CCOPIES D TO D";

/// `len` bytes of `TEXT` from `from`.
const fn cut(from: usize, len: usize) -> &'static str {
    let (_, tail) = TEXT.split_at(from);
    let (bytes, _) = tail.split_at(len);
    match core::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => "",
    }
}

/// MAX VOICES' band's words on a PRISM Part: `3 OF 20 TONES`.
pub static OF: &str = cut(44, 2);
pub static TONES: &str = cut(27, 5);

static MIX: &str = cut(0, 9);
static TONE: &str = cut(9, 4);
static HOLD: &str = cut(13, 4);
static COPIES: &str = cut(17, 6);
static ALL_MOVE: &str = cut(23, 14);
static LET_GO: &str = cut(37, 13);
static CANCEL: &str = cut(50, 7);

/// Where `COPIES A TO A` starts, and each copy line's length.
const COPY_AT: usize = 57;
const COPY_LEN: usize = 13;

static TONE_GESTURES: [Gesture<'static>; 2] = [Gesture(MIX, TONE), Gesture(HOLD, COPIES)];
static ALL_GESTURES: [Gesture<'static>; 2] = [Gesture(MIX, TONE), Gesture("", ALL_MOVE)];
static CANCELS_GESTURE: [Gesture<'static>; 1] = [Gesture(LET_GO, CANCEL)];

/// A tone page's cells: MIX + MINUS / PLUS steps the tone; held, it
/// copies one.
pub const TONE_HINT: Hint = &TONE_GESTURES;

/// A tone page's cells on ALL: the knob moves every tone that is on.
pub const ALL_HINT: Hint = &ALL_GESTURES;

/// A carry over its own source: letting go copies nothing.
pub const CANCELS: Hint = &CANCELS_GESTURE;

/// Carry line `at` (source `at / 4`, target `at % 4`).
const fn copy(at: usize) -> [Gesture<'static>; 1] {
    [Gesture(LET_GO, cut(COPY_AT + at * COPY_LEN, COPY_LEN))]
}

/// Each carry's hint, by `4 × source + target`.
static COPY_HINTS: [[Gesture<'static>; 1]; 16] = [
    copy(0),
    copy(1),
    copy(2),
    copy(3),
    copy(4),
    copy(5),
    copy(6),
    copy(7),
    copy(8),
    copy(9),
    copy(10),
    copy(11),
    copy(12),
    copy(13),
    copy(14),
    copy(15),
];

/// The hint while carrying `from` onto `to`.
pub fn copy_hint(from: Tone, to: Tone) -> Hint {
    if from == to {
        return CANCELS;
    }
    COPY_HINTS
        .get(4 * from.index() + to.index())
        .map_or(CANCELS, |hint| hint.as_slice())
}

/// TONE's words, A–D then ALL (`ToneSel::index`'s order).
pub static TONE_NAMES: [&str; 5] = ["A", "B", "C", "D", "ALL"];

/// The band's hint on a tone page's cell under `ctx`: a carry's while it
/// lasts.
pub fn band(ctx: &SlotCtx) -> Hint {
    match (ctx.prism.carry.carrying(), ctx.prism.sel) {
        (Some(from), ToneSel::One(to)) => copy_hint(from, to),
        (_, ToneSel::All) => ALL_HINT,
        (_, ToneSel::One(_)) => TONE_HINT,
    }
}
