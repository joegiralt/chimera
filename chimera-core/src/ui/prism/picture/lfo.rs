// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! L1's and L2's picture (the glyph design's `lfoPage`, after the LFO
//! plot): a lane for each destination, P, F and A, each tone's trace in
//! it signed by its depth, from a hollow playhead ring, flat through
//! DELAY and faded in over FADE; past 12 cycles a band and the rate in
//! words. The traces and FADE's share this module's window and columns.

use core::fmt::Write;

use embedded_graphics::pixelcolor::Rgb565;

use super::common::{
    Column, Level, Look, Stroke, TimeAxis, Zoom, fx, label_width, looks, px, scale_bar,
};
use super::common::{push_char, push_number};
use super::filter::{box_label, box_label_right, cut};
use super::{LfoPick, PictureCtx, Plot};
use crate::dsp::prism::lfo::LfoShape;
use crate::dsp::prism::params::ToneLfo;
use crate::ui::fmt::FmtBuf;
use crate::ui::prism::ToneSel;
use crate::ui::prism::colour::ink;
use crate::ui::tape_strip::Paint;
use crate::ui::theme;

/// The pictures' words, end to end: bank 2's (a literal is bank 1's).
static TEXT: [u8; 31] = *b"+0 HZ SDELAY  MS CT OCT%PFAL1L2";

static PLUS: &str = cut(&TEXT, 0, 1);
static ZERO: &str = cut(&TEXT, 1, 1);
static HZ: &str = cut(&TEXT, 2, 3);
static DELAY: &str = cut(&TEXT, 7, 6);
static MS: &str = cut(&TEXT, 13, 3);
static SECONDS: &str = cut(&TEXT, 5, 2);
static CT: &str = cut(&TEXT, 16, 3);
static OCT: &str = cut(&TEXT, 19, 4);
static PERCENT: &str = cut(&TEXT, 23, 1);
/// The lanes' letters, P F A, and FADE's lanes' names, L1 L2.
static LETTERS: [&str; 3] = [cut(&TEXT, 24, 1), cut(&TEXT, 25, 1), cut(&TEXT, 26, 1)];
pub(super) static NAMES: [&str; 2] = [cut(&TEXT, 27, 2), cut(&TEXT, 29, 2)];

/// L1, L2 and FADE's window, one for all three (the design's
/// `snapWin('LFO')`).
static ZOOM: Zoom = Zoom::new();

/// The cycles a trace draws before it becomes a band.
const CYCLES: f32 = 12.0;

/// LFO `pick`'s picture of `ctx` in `band`, onto `on`.
#[inline(never)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn draw(on: &mut dyn Paint, band: Plot, ctx: &PictureCtx, _anim: &[f32; 6], pick: LfoPick) {
    let which = pick_index(pick);
    let axis = axis(band, ctx, lanes_left(band));
    let lane_h = fx(band.height) / 3.0;
    let shown = looks(ctx.sel, ctx.tones.map(|tone| tone.on));
    let mut items: [[Option<Item>; 4]; 3] = [[None; 4]; 3];
    let mut lanes = [Lane { mid: 0, half: 0.0 }; 3];
    for ((row, dest), (lane, at)) in items
        .iter_mut()
        .zip(Dest::ALL.iter())
        .zip(lanes.iter_mut().zip(0_u8..))
    {
        *lane = Lane {
            mid: px(fx(band.top) + lane_h * (f32::from(at) + 0.5)),
            half: lane_h / 2.0 - 2.0,
        };
        let lit = ctx.focus == usize::from(at) + 3;
        for (slot, look) in row.iter_mut().zip(shown.iter().flatten()) {
            let Some(lfo) = lfo_of(ctx, *look, which) else {
                continue;
            };
            let amp = dest.share(&lfo);
            if amp == 0.0 && !look.picked {
                continue;
            }
            let wide = look.picked && (lit || ctx.focus <= 2);
            *slot = Some(Item {
                look: *look,
                trace: Trace::of(&lfo, *look, which, 20),
                amp,
                lane: *lane,
                stroke: trace_stroke(*look, look.level, wide),
                fill: (look.picked && amp != 0.0).then_some(Level::Fill),
                cone: None,
                phases: None,
                words: look.picked && *dest == Dest::Amp,
            });
        }
    }
    let rules = |column: &mut Column, x: i32| {
        if (x - axis.left) % 2_i32 == 0_i32 {
            for lane in &lanes {
                column.set(lane.mid, theme::FAINT);
            }
        }
    };
    run((on, band), axis, items.as_flattened_mut(), rules);
    let delay_lit = if ctx.focus == 2 {
        lit_color(ctx)
    } else {
        theme::MID
    };
    for item in items.as_flattened().iter().flatten() {
        if item.look.picked {
            ring(on, (axis.left + 2_i32, item.lane.mid), theme::INK2);
            let delay = item.trace.delay_s;
            if delay > 0.0 && delay < axis.window {
                let x = px(axis.x(delay));
                on.rect(x, item.lane.mid + 3_i32, 1, 3, delay_lit);
            }
        }
        edge_words(on, axis, item);
    }
    let picked = picked_lfo(ctx, which);
    for ((dest, lane), at) in Dest::ALL.iter().zip(lanes.iter()).zip(3_usize..) {
        let mut words = FmtBuf::new();
        dest.words(&mut words, picked.as_ref());
        let color = if ctx.focus == at {
            lit_color(ctx)
        } else {
            theme::MID
        };
        on.label(words.as_str(), band.left, lane.mid + 3_i32, color);
    }
    if let Some(lfo) = picked
        && ctx.focus == 2
        && seconds(lfo.delay) < axis.window
    {
        let mut words = FmtBuf::new();
        words.write_str(DELAY).ok();
        time_words(&mut words, seconds(lfo.delay));
        let at = (axis.left + 2_i32, band.top + 8_i32);
        box_label(on, words.as_str(), at, false, lit_color(ctx));
    }
    scale_bar(on, band, axis, None);
}

/// Where the lanes' traces start in `band`: clear of the widest word a
/// lane can print (its letter and a depth at either end of `i8`), with
/// room for the playhead ring.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn lanes_left(band: Plot) -> i32 {
    let mut widest = 0_i32;
    for depth in [i8::MIN, i8::MAX] {
        let lfo = ToneLfo {
            pitch: depth,
            filter: depth,
            amp: depth,
            ..ToneLfo::DEFAULT
        };
        for dest in Dest::ALL {
            let mut words = FmtBuf::new();
            dest.words(&mut words, Some(&lfo));
            widest = widest.max(label_width(words.as_str()));
        }
    }
    band.left + widest + RING_CLEAR
}

/// The columns between a lane's word and its trace: the ring reaches a
/// pixel left of the trace's start, and a gap of two.
const RING_CLEAR: i32 = 4;

/// A time byte in seconds, `params::time_s`'s law (0, then 1 ms doubling
/// every 8 steps). The picture's own copies of the laws: called from
/// here, the engine's would be linked out of line in bank 1.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn seconds(byte: u8) -> f32 {
    if byte == 0 {
        0.0
    } else {
        0.001 * libm::exp2f(f32::from(byte) / 8.0)
    }
}

/// A RATE byte in Hz, `params::rate_hz`'s law.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn hertz(byte: u8) -> f32 {
    0.05 * libm::exp2f(f32::from(byte) / 14.0)
}

/// A pitch depth in cents, `params::depth_cents`'s law (squared).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn cents(depth: i8) -> f32 {
    let depth = f32::from(depth);
    depth * depth.abs() * 0.12
}

/// LFO `pick`'s place in a tone's two.
pub(super) const fn pick_index(pick: LfoPick) -> usize {
    match pick {
        LfoPick::L1 => 0,
        LfoPick::L2 => 1,
    }
}

/// Tone `look`'s LFO `which`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub(super) fn lfo_of(ctx: &PictureCtx, look: Look, which: usize) -> Option<ToneLfo> {
    ctx.tones
        .get(look.tone.index())
        .and_then(|tone| tone.mods.lfos.get(which))
        .copied()
}

/// The picked tone's LFO `which`; none on ALL.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn picked_lfo(ctx: &PictureCtx, which: usize) -> Option<ToneLfo> {
    let ToneSel::One(tone) = ctx.sel else {
        return None;
    };
    ctx.tones
        .get(tone.index())
        .and_then(|tone| tone.mods.lfos.get(which))
        .copied()
}

/// The window from `left` to the band's last column: the scaled tones'
/// delays, fades and two cycles (10 s at most), at least 0.25 s.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub(super) fn axis(band: Plot, ctx: &PictureCtx, left: i32) -> TimeAxis {
    let mut need = 0.25_f32;
    // The picked tone, or on ALL each tone that is on (`common::
    // scale_tones`, a loop here: its iterator would be bank 1's).
    for (look, at) in ctx.tones.iter().zip(0_usize..) {
        let scaled = match ctx.sel {
            ToneSel::All => look.on,
            ToneSel::One(tone) => tone.index() == at,
        };
        if !scaled {
            continue;
        }
        for lfo in &look.mods.lfos {
            let cycles = (2.0 / hertz(lfo.rate)).min(10.0);
            need = need.max(seconds(lfo.delay) + seconds(lfo.fade) + cycles);
        }
    }
    TimeAxis {
        left,
        right: band.right() - 1_i32,
        window: ZOOM.window(need),
    }
}

/// The selection's colour for a lit word: the accent on ALL, the picked
/// tone's ink, or MID for a tone that is off.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub(super) fn lit_color(ctx: &PictureCtx) -> Rgb565 {
    match ctx.sel {
        ToneSel::All => theme::ACCENT,
        ToneSel::One(tone) if ctx.tones.get(tone.index()).is_some_and(|tone| tone.on) => ink(tone),
        ToneSel::One(_) => theme::MID,
    }
}

/// A trace's stroke for `look` at `level`, 2 px and glowing when `wide`;
/// a dark tone's dotted.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub(super) fn trace_stroke(look: Look, level: Level, wide: bool) -> Stroke {
    if look.dark {
        return Stroke::new(look.color, Level::Full).dotted(2);
    }
    let stroke = Stroke::new(look.color, level);
    if wide {
        stroke.wide(2).glowing(Level::Glow)
    } else {
        stroke
    }
}

/// `value` to `places` decimals (0, 1 or 2) onto `words`, by
/// `push_number` (`ui::fmt::fixed`'s rounding, no format strings).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub(super) fn push_fixed(words: &mut FmtBuf, value: f32, places: u32) {
    let scale = match places {
        0 => 1_i32,
        1 => 10_i32,
        _ => 100_i32,
    };
    let whole = px(value * fx(scale));
    if whole < 0_i32 {
        push_char(words, '-');
    }
    let size = whole.abs();
    push_number(words, size / scale);
    if scale > 1_i32 {
        push_char(words, '.');
        let part = size % scale;
        if scale == 100_i32 && part < 10_i32 {
            push_char(words, '0');
        }
        push_number(words, part);
    }
}

/// `seconds` as the design's time words: `0 MS`, `4.5 MS`, `120 MS`,
/// `1.20 S`, `13.5 S`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn time_words(words: &mut FmtBuf, seconds: f32) {
    if seconds <= 0.0 {
        words.write_str(ZERO).ok();
        words.write_str(MS).ok();
    } else if seconds < 0.01 {
        push_fixed(words, seconds * 1000.0, 1);
        words.write_str(MS).ok();
    } else if seconds < 1.0 {
        push_fixed(words, seconds * 1000.0, 0);
        words.write_str(MS).ok();
    } else if seconds < 10.0 {
        push_fixed(words, seconds, 2);
        words.write_str(SECONDS).ok();
    } else {
        push_fixed(words, seconds, 1);
        words.write_str(SECONDS).ok();
    }
}

/// A hollow ring of radius 2 at `(x, y)`: the playhead (the design's
/// `ring`: `|d − r| < 0.6`).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub(super) fn ring(on: &mut dyn Paint, (x, y): (i32, i32), color: Rgb565) {
    for dy in -3_i32..=3_i32 {
        for dx in -3_i32..=3_i32 {
            let square = dx * dx + dy * dy;
            if matches!(square, 2_i32 | 4_i32 | 5_i32) {
                on.rect(x + dx, y + dy, 1, 1, color);
            }
        }
    }
}

/// What an LFO lane moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Dest {
    Pitch,
    Filter,
    Amp,
}

impl Dest {
    pub(super) const ALL: [Dest; 3] = [Dest::Pitch, Dest::Filter, Dest::Amp];

    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn depth(self, lfo: &ToneLfo) -> i8 {
        match self {
            Dest::Pitch => lfo.pitch,
            Dest::Filter => lfo.filter,
            Dest::Amp => lfo.amp,
        }
    }

    /// `lfo`'s depth here as a share of the lane's half, signed: cents on
    /// PITCH's log scale, octaves and per cent under a square root.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub(super) fn share(self, lfo: &ToneLfo) -> f32 {
        let depth = self.depth(lfo);
        let size = match self {
            Dest::Pitch => {
                let size = cents(depth).abs();
                libm::log2f(1.0 + size / 25.0) / libm::log2f(49.0)
            }
            Dest::Filter => libm::sqrtf(f32::from(depth.unsigned_abs()) / 120.0),
            Dest::Amp => libm::sqrtf(f32::from(depth.unsigned_abs()) / 100.0),
        };
        if depth < 0 { -size } else { size }
    }

    /// The lane's word: its letter, and the picked tone's depth in its
    /// unit (`P +10 CT`, `F +0.70 OCT`, `A +12%`, `P 0`).
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn words(self, words: &mut FmtBuf, lfo: Option<&ToneLfo>) {
        let letter = match self {
            Dest::Pitch => LETTERS[0],
            Dest::Filter => LETTERS[1],
            Dest::Amp => LETTERS[2],
        };
        words.write_str(letter).ok();
        let Some(lfo) = lfo else {
            return;
        };
        words.write_char(' ').ok();
        let depth = self.depth(lfo);
        if depth == 0 {
            words.write_str(ZERO).ok();
            return;
        }
        let (value, places, unit) = match self {
            Dest::Pitch => (libm::roundf(cents(depth)), 0, CT),
            Dest::Filter => (f32::from(depth) / 20.0, 2, OCT),
            Dest::Amp => (f32::from(depth), 0, PERCENT),
        };
        if value > 0.0 {
            words.write_str(PLUS).ok();
        }
        push_fixed(words, value, places);
        words.write_str(unit).ok();
    }
}

/// An LFO as the picture traces it (the design's `lfoVal`): from its
/// start phase after DELAY, faded in over FADE; S&H and RND from a fixed
/// seed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Trace {
    shape: LfoShape,
    rate_hz: f32,
    pub(super) delay_s: f32,
    fade_s: f32,
    /// The start phase, 0 … 1: 0 key-triggered, else a fixed pick.
    phase: f32,
    seed: u32,
}

impl Trace {
    /// Tone `look`'s LFO `lfo` (its `which`), its random steps from
    /// `seed` and the tone.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub(super) fn of(lfo: &ToneLfo, look: Look, which: usize, seed: u32) -> Trace {
        let tone = u32::try_from(look.tone.index()).unwrap_or(0);
        let which = u32::try_from(which).unwrap_or(0);
        let phase = if lfo.key_trigger {
            0.0
        } else {
            (hash(11 + tone, which) + 1.0) / 2.0
        };
        Trace {
            shape: lfo.shape,
            rate_hz: hertz(lfo.rate),
            delay_s: seconds(lfo.delay),
            fade_s: seconds(lfo.fade),
            phase,
            seed: seed + tone,
        }
    }

    /// The fade-in at `seconds`, 0 … 1.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub(super) fn fade_at(self, seconds: f32) -> f32 {
        let past = seconds - self.delay_s;
        if past <= 0.0 {
            0.0
        } else if self.fade_s > 0.0 {
            (past / self.fade_s).min(1.0)
        } else {
            1.0_f32
        }
    }

    /// Where it stops tracing and becomes a band: 12 cycles on.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub(super) fn cap(self) -> f32 {
        self.delay_s + CYCLES / self.rate_hz
    }

    /// The value at `seconds`, −1 … 1, faded.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub(super) fn at(self, seconds: f32) -> f32 {
        let past = seconds - self.delay_s;
        if past <= 0.0 {
            return 0.0;
        }
        let turns = self.phase + self.rate_hz * past;
        let whole = libm::floorf(turns);
        let turn = turns - whole;
        let cycle = u32::try_from(px(whole)).unwrap_or(0);
        let value = match self.shape {
            LfoShape::Tri => 4.0_f32 * (turn - 0.5_f32).abs() - 1.0_f32,
            LfoShape::Saw => 1.0_f32 - 2.0_f32 * turn,
            LfoShape::Sqr => {
                if turn < 0.5_f32 {
                    1.0_f32
                } else {
                    -1.0_f32
                }
            }
            LfoShape::SampleHold => hash(self.seed, cycle),
            LfoShape::Random => {
                let from = hash(self.seed, cycle);
                from + (hash(self.seed, cycle + 1) - from) * turn
            }
        };
        value * self.fade_at(seconds)
    }
}

/// −1 … 1 from `seed` and `step` (the design's `hash`, in exact 32-bit
/// wraps).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn hash(seed: u32, step: u32) -> f32 {
    let mut mix = seed
        .wrapping_mul(374_761_393)
        .wrapping_add(step.wrapping_mul(668_265_263));
    mix = (mix ^ (mix >> 13_u32)).wrapping_mul(1_274_126_177);
    mix ^= mix >> 16_u32;
    let high = u16::try_from(mix >> 16_u32).unwrap_or(u16::MAX);
    let low = u16::try_from(mix & 0xffff).unwrap_or(u16::MAX);
    let share = (f32::from(high) + f32::from(low) / 65_536.0) / 65_536.0;
    share * 2.0 - 1.0
}

/// A lane: its midline row and half its height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Lane {
    pub mid: i32,
    pub half: f32,
}

/// One tone's trace in one lane, as the columns draw it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Item {
    pub look: Look,
    pub trace: Trace,
    /// Its depth, a signed share of the lane's half.
    pub amp: f32,
    pub lane: Lane,
    pub stroke: Stroke,
    /// Light from the trace to the midline.
    pub fill: Option<Level>,
    /// FADE's cone: the fade-in's two edges.
    pub cone: Option<[Stroke; 2]>,
    /// FADE's phase band: where any note's start phase may put it.
    pub phases: Option<Level>,
    /// Its rate past 12 cycles in words.
    pub words: bool,
}

/// Light on the rows strictly between `from` and `to` (the design's
/// `fillCols`).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn between(column: &mut Column, (from, to): (f32, f32), color: Rgb565, level: Level) {
    let (low, high) = (px(from.min(to)), px(from.max(to)));
    if high - low > 1_i32 {
        column.span((low + 1_i32, high - 1_i32), color, level);
    }
}

/// `items` over `axis`'s columns of `band`, `rules` set under them
/// first.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub(super) fn run(
    (on, band): (&mut dyn Paint, Plot),
    axis: TimeAxis,
    items: &mut [Option<Item>],
    rules: impl Fn(&mut Column, i32),
) {
    for x in axis.left..=axis.right {
        let mut column = Column::new(band, x);
        rules(&mut column, x);
        let seconds = axis.seconds_at(x);
        for item in items.iter_mut().flatten() {
            let (mid, color) = (fx(item.lane.mid), item.look.color);
            let trace = item.trace;
            let reach = item.lane.half * item.amp * trace.fade_at(seconds);
            if let Some(cone) = &mut item.cone {
                cone[0].at(&mut column, Some(mid - reach));
                cone[1].at(&mut column, Some(mid + reach));
            }
            if let Some(level) = item.phases {
                between(&mut column, (mid - reach, mid + reach), color, level);
            }
            let y = (seconds <= trace.cap())
                .then(|| mid - item.lane.half * item.amp * trace.at(seconds));
            if let (Some(level), Some(y)) = (item.fill, y) {
                between(&mut column, (y, mid), color, level);
            }
            item.stroke.at(&mut column, y);
            if trace.cap() < axis.window && x >= px(axis.x(trace.cap())) {
                let level = if item.look.picked {
                    Level::Fill
                } else {
                    Level::Faint
                };
                let edge = reach.abs() + 1.0;
                between(&mut column, (mid - edge, mid + edge), color, level);
            }
        }
        column.paint(on);
    }
}

/// `item`'s words at the window's edge: its rate once it is a band. (A
/// delay never outlasts the window: the window fits it, to 60 s.)
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub(super) fn edge_words(on: &mut dyn Paint, axis: TimeAxis, item: &Item) {
    if !item.words {
        return;
    }
    let trace = item.trace;
    // A column in: the box's clearing runs a pixel past its words.
    let at = (axis.right - 1_i32, item.lane.mid + 3_i32);
    let color = item.look.color;
    if trace.cap() < axis.window {
        let mut words = FmtBuf::new();
        let places = if trace.rate_hz < 10.0 { 1_u32 } else { 0_u32 };
        push_fixed(&mut words, trace.rate_hz, places);
        words.write_str(HZ).ok();
        box_label_right(on, words.as_str(), at, color);
    }
}
