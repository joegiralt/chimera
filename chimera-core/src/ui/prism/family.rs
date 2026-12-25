// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! WAVE's families (the glyph design's `FAMILIES`): the waves grouped by
//! sound, GLASS under BELL. FAMILY steps OFF, BASIC … NOISE, its OFF the
//! tone's ON; WAVE walks the waves in this order. The codes stay the
//! disk's: only the order a turn takes is new.

use core::fmt::Write;

use super::hints::{ALL_FAMILY, ALL_WAVE, DASH, FAMILY_NAMES, OF, OFF, WAVE_AT, WAVE_OFF};
use super::picture::common::{push_char, push_number};
use super::select::ToneSel;
use super::{CellWords, PrismCell};
use crate::addr::{BlockRead, ParamAddr};
use crate::dsp::prism::params::{ToneParams, Wave};
use crate::ui::UiState;
use crate::ui::block_def::Half;
use crate::ui::fmt::FmtBuf;
use crate::ui::view::SlotCtx;

/// A family of waves, in FAMILY's order after OFF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Basic,
    Algo,
    Vox,
    Bell,
    Keys,
    Pluck,
    Hit,
    Noise,
}

/// The families in order.
pub const FAMILIES: [Family; 8] = [
    Family::Basic,
    Family::Algo,
    Family::Vox,
    Family::Bell,
    Family::Keys,
    Family::Pluck,
    Family::Hit,
    Family::Noise,
];

/// Each family's count of waves, in `FAMILIES`' order.
static COUNTS: [u8; 8] = [5, 11, 2, 3, 2, 1, 1, 1];

/// The wave count (`WAVE_IDENTS`): every code once in `ORDER`.
pub const WAVES: usize = 26;

/// The wave codes in family order: BASIC TRI SAW SQR P25 P12; ALGO W1–W8
/// TSAW RSQR SSAW; VOX AH OO; BELL RING RINGHI GLASS; KEYS KEYS TINE;
/// PLUCK WOOD; HIT CHIFF; NOISE.
pub static ORDER: [u8; WAVES] = [
    8, 9, 10, 11, 12, // BASIC
    0, 1, 2, 3, 4, 5, 6, 7, 13, 14, 15, // ALGO
    19, 20, // VOX
    16, 18, 21, // BELL
    17, 22, // KEYS
    24, // PLUCK
    23, // HIT
    25, // NOISE
];

impl Family {
    /// Its place in `FAMILIES`.
    pub fn index(self) -> usize {
        FAMILIES
            .iter()
            .position(|&family| family == self)
            .unwrap_or(0)
    }

    pub fn name(self) -> &'static str {
        FAMILY_NAMES.get(self.index()).copied().unwrap_or("")
    }

    /// Its waves' first place in `ORDER` and their count.
    fn span(self) -> (usize, usize) {
        let index = self.index();
        let first = COUNTS
            .iter()
            .take(index)
            .map(|&count| usize::from(count))
            .sum();
        let count = COUNTS.get(index).copied().map_or(0, usize::from);
        (first, count)
    }
}

/// Wave `wave`'s place in `ORDER`.
pub fn rank(wave: Wave) -> usize {
    ORDER
        .iter()
        .position(|&code| code == wave.code())
        .unwrap_or(0)
}

/// The wave at `ORDER`'s place `at`, or the last.
fn at_rank(at: usize) -> Wave {
    let code = ORDER.get(at).or(ORDER.last()).copied().unwrap_or(0);
    Wave::from_code(code).unwrap_or(Wave::SAW)
}

/// The family `wave` is in.
pub fn family(wave: Wave) -> Family {
    let at = rank(wave);
    FAMILIES
        .into_iter()
        .find(|family| {
            let (first, count) = family.span();
            (first..first + count).contains(&at)
        })
        .unwrap_or(Family::Basic)
}

/// `wave`'s place in its family, from 1, and the family's count.
pub fn place(wave: Wave) -> (u8, u8) {
    let (first, count) = family(wave).span();
    let nth = rank(wave).saturating_sub(first) + 1;
    (
        u8::try_from(nth).unwrap_or(1),
        u8::try_from(count).unwrap_or(1),
    )
}

/// WAVE turned `delta`: along `ORDER`, stopping at its ends.
pub fn step_wave(wave: Wave, delta: i8) -> Wave {
    let at = rank(wave).saturating_add_signed(isize::from(delta));
    at_rank(at.min(WAVES - 1))
}

/// FAMILY's place: 0 OFF, then each family from 1.
pub fn position(on: bool, wave: Wave) -> usize {
    if on { family(wave).index() + 1 } else { 0 }
}

/// FAMILY turned `delta` on a tone `on` with `wave`: below BASIC is OFF,
/// the tone off and its wave kept; up from OFF the tone is back on its
/// own wave's family; another family lands on its first wave.
pub fn step_family(on: bool, wave: Wave, delta: i8) -> (bool, Wave) {
    let from = position(on, wave);
    let to = from
        .saturating_add_signed(isize::from(delta))
        .min(FAMILIES.len());
    if to == 0 {
        return (false, wave);
    }
    if from == 0 || to == from {
        return (true, wave);
    }
    let family = FAMILIES.get(to - 1).copied().unwrap_or(Family::Basic);
    (true, at_rank(family.span().0))
}

// ---------------------------------------------------------------- cells

/// The picked tone's ON and WAVE on `sound`; none on ALL.
fn picked(ctx: &SlotCtx, sound: &dyn BlockRead) -> Option<(bool, Wave)> {
    let ToneSel::One(tone) = ctx.prism.sel else {
        return None;
    };
    let block = sound.block(Half::Tone.block(tone))?;
    let wave = Wave::from_code(block.enum_code(ToneParams::WAVE)?)?;
    Some((block.get(ToneParams::ON) > 0.5, wave))
}

/// `at` of `of` as a knob's 0..1.
fn share(at: usize, of: usize) -> f32 {
    let to_f32 = |count: usize| f32::from(u8::try_from(count).unwrap_or(u8::MAX));
    to_f32(at) / to_f32(of).max(1.0)
}

/// FAMILY's or WAVE's words: `WAVE · BELL 3 OF 3` (or `WAVE · OFF`) over
/// the family's name or the wave's ident; on ALL the grid's blank.
pub(super) fn words(cell: PrismCell, ctx: &SlotCtx, sound: &dyn BlockRead) -> CellWords {
    let (mut label, mut value) = (FmtBuf::new(), FmtBuf::new());
    let is_family = cell == PrismCell::Family;
    let Some((on, wave)) = picked(ctx, sound) else {
        label
            .write_str(if is_family { ALL_FAMILY } else { ALL_WAVE })
            .ok();
        value.write_str(DASH).ok();
        return CellWords {
            label,
            value,
            level: 0.0,
        };
    };
    if on {
        let (nth, count) = place(wave);
        let name = family(wave).name();
        label.write_str(WAVE_AT).ok();
        label.write_str(name).ok();
        push_char(&mut label, ' ');
        push_number(&mut label, i32::from(nth));
        label.write_str(OF).ok();
        push_number(&mut label, i32::from(count));
    } else {
        label.write_str(WAVE_OFF).ok();
    }
    let level = if is_family {
        value
            .write_str(if on { family(wave).name() } else { OFF })
            .ok();
        share(position(on, wave), FAMILIES.len())
    } else {
        value.write_str(wave.ident()).ok();
        share(rank(wave), WAVES - 1)
    };
    CellWords {
        label,
        value,
        level,
    }
}

/// A turn of `delta` on FAMILY or WAVE of the picked tone; none on ALL.
pub(super) fn turn(ui: &mut UiState, cell: PrismCell, delta: i8) {
    let ToneSel::One(tone) = ui.prism.sel else {
        return;
    };
    let part = ui.active_part;
    let tone_now = ui.project.part(part).sound.params.prism().tone(tone);
    let (was_on, was) = (tone_now.on, tone_now.wave);
    let (on, wave) = if cell == PrismCell::Family {
        step_family(was_on, was, delta)
    } else {
        (was_on, step_wave(was, delta))
    };
    let block = Half::Tone.block(tone);
    if on != was_on {
        let to = if on { 1.0 } else { 0.0 };
        ui.edit_to(part, ParamAddr::new(block, ToneParams::ON), to);
    }
    if wave != was {
        let to = f32::from(wave.code());
        ui.edit_to(part, ParamAddr::new(block, ToneParams::WAVE), to);
    }
}
