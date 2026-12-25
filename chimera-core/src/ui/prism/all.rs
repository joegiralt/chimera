// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! ALL (ADR 0417): a cell turned on ALL moves every tone that is on by
//! the same steps, stopping where the first of them meets its end, so
//! the tones keep their differences. A choice (WAVE, F.MODE, a SHAPE)
//! reads a dash and ignores turns. The cell reads the steps moved since
//! ALL was entered on this page, forgotten when the Sound changes
//! under it; its foot holds a bar per tone that is
//! on, in the tone's colour.

use super::colour::ink;
use crate::addr::{BlockRead, ParamAddr, Tone};
use crate::block::{ParamId, ParamKind, ParamSpec, Scale, ValFmt, find_spec};
use crate::dsp::clampf;
use crate::dsp::prism::convert::trunc_i16;
use crate::dsp::prism::params::ToneParams;
use crate::params::ParamSnapshot;
use crate::ui::UiState;
use crate::ui::block_def::Half;
use crate::ui::tape_strip::Paint;

/// The steps one ALL cell has moved the tones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shifted {
    id: ParamId,
    half: Half,
    steps: i16,
}

/// What ALL's cells have moved on this page; empty again when ALL is
/// entered or the page changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllShift {
    cells: [Option<Shifted>; 6],
}

impl AllShift {
    pub const NEW: AllShift = AllShift { cells: [None; 6] };

    /// The steps the `id` cell of `half` has moved the tones.
    pub fn steps(&self, id: ParamId, half: Half) -> i16 {
        self.cells
            .iter()
            .flatten()
            .find(|cell| cell.id == id && cell.half == half)
            .map_or(0, |cell| cell.steps)
    }

    /// `steps` more on the `id` cell of `half`.
    fn add(&mut self, id: ParamId, half: Half, steps: i16) {
        let mine = |cell: &&mut Option<Shifted>| {
            cell.is_none_or(|cell| cell.id == id && cell.half == half)
        };
        if let Some(cell) = self.cells.iter_mut().find(mine) {
            let was = cell.map_or(0, |cell| cell.steps);
            *cell = Some(Shifted {
                id,
                half,
                steps: was.saturating_add(steps),
            });
        }
    }
}

/// Whether ALL moves a param of `spec`: a choice it can't keep apart.
pub fn shiftable(spec: &ParamSpec) -> bool {
    spec.kind != ParamKind::Enum && !matches!(spec.fmt, ValFmt::Names(_))
}

/// The param `id` of `half`'s spec, when ALL moves it.
fn spec_of(half: Half, id: ParamId) -> Option<&'static ParamSpec> {
    find_spec(half.block(Tone::A).specs(), id).filter(|spec| shiftable(spec))
}

/// Whether tone `tone` of `sound` is on.
pub fn is_on(sound: &dyn BlockRead, tone: Tone) -> bool {
    sound
        .block(Half::Tone.block(tone))
        .is_some_and(|block| block.get(ToneParams::ON) > 0.5)
}

/// The tones of `sound` that are on.
fn on_tones(sound: &ParamSnapshot) -> impl Iterator<Item = Tone> + '_ {
    Tone::ALL
        .into_iter()
        .filter(|&tone| sound.prism().tone(tone).on)
}

/// Tone `tone`'s stored `id` of `half`.
fn stored(sound: &ParamSnapshot, half: Half, tone: Tone, id: ParamId) -> f32 {
    sound
        .block(half.block(tone))
        .map_or(0.0, |block| block.get(id))
}

/// Whole steps of `spec` from `from` to `to` (`to` past `from`): a hair
/// under a step is a step, as float steps land just short.
fn steps_between(spec: &ParamSpec, from: f32, to: f32) -> i16 {
    if spec.step <= 0.0 {
        return 0;
    }
    let span = match spec.scale {
        Scale::Linear => to - from,
        Scale::Octaves if from > 0.0 => libm::log2f(to / from),
        Scale::Octaves => 0.0,
    };
    trunc_i16(libm::floorf(span / spec.step + 1e-3)).max(0)
}

/// `detents` clamped so no tone that is on passes an end of `id`'s spec.
pub fn room(sound: &ParamSnapshot, half: Half, id: ParamId, detents: i16) -> i16 {
    let Some(spec) = spec_of(half, id) else {
        return 0;
    };
    let mut applied = detents;
    let mut any = false;
    for tone in on_tones(sound) {
        any = true;
        let now = stored(sound, half, tone, id);
        let up = steps_between(spec, now, spec.max);
        let down = steps_between(spec, spec.min, now);
        applied = applied.clamp(-down, up);
    }
    if any { applied } else { 0 }
}

/// ALL's steps forgotten when the active Part's Sound was written by
/// anything but ALL's own turn: a program change, a load, a CC. Their
/// count would no longer be the tones' move.
pub(super) fn check(ui: &mut UiState) {
    let now = stamp_of(ui, ui.active_part);
    if ui.prism.all_on != now {
        ui.prism.all = AllShift::NEW;
        ui.prism.all_on = now;
    }
}

/// Part `part`'s Sound stamp, its low half: a Sound 65 536 writes on
/// from the last one seen is the one miss.
fn stamp_of(ui: &UiState, part: crate::project::PartId) -> u16 {
    let [low, high, ..] = ui.project.part(part).sound.stamp().key().to_le_bytes();
    u16::from_le_bytes([low, high])
}

/// ALL's turn of `delta` on the `id` cell of `half`: every tone that is
/// on moved alike, through the cells' own write.
pub(super) fn turn(ui: &mut UiState, half: Half, id: ParamId, delta: i8) {
    check(ui);
    let part = ui.active_part;
    let sound = &ui.project.part(part).sound.params;
    let applied = room(sound, half, id, i16::from(delta));
    let Some(spec) = spec_of(half, id) else {
        return;
    };
    if applied == 0 {
        return;
    }
    let tones: [Option<(Tone, f32)>; 4] = Tone::ALL.map(|tone| {
        sound
            .prism()
            .tone(tone)
            .on
            .then(|| (tone, stored(sound, half, tone, id)))
    });
    let by = f32::from(applied) * spec.step;
    for (tone, now) in tones.into_iter().flatten() {
        let addr = ParamAddr {
            block: half.block(tone),
            param: id,
        };
        // `edit_to` clamps and rounds, as a turn does.
        let to = match spec.scale {
            Scale::Linear => now + by,
            Scale::Octaves => now * libm::exp2f(by),
        };
        ui.edit_to(part, addr, to);
    }
    ui.prism.all.add(id, half, applied);
    ui.prism.all_on = stamp_of(ui, part);
}

/// Where the bars sit beside a cell's value: their left edge from the
/// cell's, the first one's top below its label's baseline, and each
/// next one's below it (a bar 3 px tall, 2 px apart).
const BAR_DX: i32 = 46;
const BAR_DY: i32 = 6;
const BAR_PITCH: i32 = 5;
const BAR_H: i32 = 3;

/// The bars of the `id` cell of `half`: per tone that is on, in
/// tone order, its width (`1 + round(norm × 14)`).
pub fn bars(sound: &ParamSnapshot, half: Half, id: ParamId) -> [Option<(Tone, i32)>; 4] {
    let mut out = [None; 4];
    let Some(spec) = spec_of(half, id) else {
        return out;
    };
    for (slot, tone) in out.iter_mut().zip(on_tones(sound)) {
        let norm = clampf(spec.normalize(stored(sound, half, tone, id)), 0.0, 1.0);
        let width = 1_i32 + i32::from(trunc_i16(libm::roundf(norm * 14.0)));
        *slot = Some((tone, width));
    }
    out
}

/// The bars of the `id` cell of `half` onto `on`, beside the value of
/// the cell at `x` whose label sits on `y`: a row a tone, in tone order.
pub(super) fn foot(
    on: &mut dyn Paint,
    sound: &ParamSnapshot,
    half: Half,
    id: ParamId,
    x: i32,
    y: i32,
) {
    let mut top = y + BAR_DY;
    for (tone, width) in bars(sound, half, id).into_iter().flatten() {
        on.rect(x + BAR_DX, top, width, BAR_H, ink(tone));
        top += BAR_PITCH;
    }
}
