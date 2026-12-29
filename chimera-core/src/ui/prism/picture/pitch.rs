// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PITCH's picture (the glyph design's `G['PITCH']`): the envelope plot
//! (nodes, stage labels, the focused stage lit) bipolar about the played
//! note. The engine is linear in cents, so a column takes its cents first
//! and maps them to a log scale, where a few cents still show; ticks mark
//! a semitone (`1st`) and an octave (`8va`) each way. T3 is what letting
//! go mid-bend does: a dotted ramp after the note-off. The axis zooms to
//! the picked tone, with a scale bar.
//!
//! Each function sits in an explicit `.text.12chimera_core2ui5prism.*`
//! section: `prism_ui`'s glob still places it in bank 2, and LLVM's machine
//! outliner takes nothing from a function with its own section, so no
//! shared helper of it lands in bank 1 (ADR 0175).

use embedded_graphics::pixelcolor::Rgb565;

use super::common::{
    Column, Level, Look, Stroke, TimeAxis, Zoom, fx, looks, px, scale_bar, scale_tones, tone_tag,
};
use super::wave::{OCTAVE, SEMITONE, STAGES, fill_between, on_bg, ray};
use super::{PictureCtx, Plot, ToneLook};
use crate::dsp::prism::params::depth_cents;
use crate::ui::tape_strip::Paint;
use crate::ui::theme;

/// PITCH's window, kept between frames for its hysteresis.
static ZOOM: Zoom = Zoom::new();

/// `log2(49)`: an octave (1200 ct) on the scale's full height.
const OCTAVE_LOG: f32 = 5.614_71;

/// The ticks each way: a semitone and an octave.
static TICKS: [(f32, &str); 2] = [(100.0, SEMITONE), (1_200.0, OCTAVE)];

/// A stage's time byte in seconds: `params::time_s`, here so bank 2
/// keeps its own copy (the engine's out-of-line one sits in bank 1).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn stage_s(byte: u8) -> f32 {
    if byte == 0 {
        0.0
    } else {
        0.001 * libm::exp2f(f32::from(byte) / 8.0)
    }
}

/// The cents axis: the note at `mid`, an octave `half` px each way, log.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CentsAxis {
    pub top: i32,
    pub base: i32,
    pub mid: i32,
    pub half: f32,
}

impl CentsAxis {
    /// The axis in `band`: its top two rows in, its base twelve up for
    /// the stage labels.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn of(band: Plot) -> CentsAxis {
        let top = band.top + 2_i32;
        let base = band.bottom() - 1_i32 - 12_i32;
        CentsAxis {
            top,
            base,
            mid: px(fx(top + base) / 2.0),
            half: fx(base - top) / 2.0 - 1.0,
        }
    }

    /// The row of `cents`, up for a rise. Inlined: a shared call to it is
    /// what the machine outliner moves into bank 1 (ADR 0175).
    #[inline(always)]
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn y(self, cents: f32) -> f32 {
        let size = libm::log2f(1.0 + cents.abs() / 25.0) / OCTAVE_LOG * self.half;
        fx(self.mid) - if cents < 0.0 { -size } else { size }
    }
}

/// A tone's pitch envelope: T1 from START to MID, T2 back to the note,
/// T3 the release; DEPTH in cents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchEnv {
    pub start: f32,
    pub mid: f32,
    pub t1: f32,
    pub t2: f32,
    pub t3: f32,
    pub depth: f32,
}

impl PitchEnv {
    /// Tone `look`'s envelope.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn of(look: &ToneLook) -> PitchEnv {
        let mods = &look.mods;
        PitchEnv {
            start: f32::from(mods.pitch_start) / 100.0,
            mid: f32::from(mods.pitch_mid) / 100.0,
            t1: stage_s(mods.pitch_t1),
            t2: stage_s(mods.pitch_t2),
            t3: stage_s(mods.pitch_t3),
            depth: depth_cents(mods.pitch_depth),
        }
    }

    /// T1 and T2 together: when the bend is back on the note.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn done(self) -> f32 {
        self.t1 + self.t2
    }

    /// The bend at `seconds`, cents.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn cents(self, seconds: f32) -> f32 {
        let share = if seconds < self.t1 {
            self.start + (self.mid - self.start) * seconds / self.t1
        } else if seconds < self.done() {
            self.mid * (1.0 - (seconds - self.t1) / self.t2)
        } else {
            0.0
        };
        self.depth * share
    }

    /// Where a let-go mid-bend starts T3 from, cents: MID, or START with
    /// no MID.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    pub fn release_from(self) -> f32 {
        let from = if self.mid == 0.0 {
            self.start
        } else {
            self.mid
        };
        self.depth * from
    }
}

/// The column of node `seconds` on `time`, held to its end.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn node(time: TimeAxis, seconds: f32) -> i32 {
    px(time.x(seconds).min(fx(time.right)))
}

/// The stage `focus` lights between the nodes (0: T1, 1: T2), if any.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn lit_stage(focus: usize) -> Option<usize> {
    match focus {
        1 | 2 => Some(0),
        3 => Some(1),
        _ => None,
    }
}

/// One tone's plot.
struct Trace {
    look: Look,
    env: PitchEnv,
    curve: Stroke,
    /// The lit stage drawn again over it, bright.
    stage: Option<(i32, i32, Stroke)>,
    /// The nodes' columns: the start, T1's end, T2's end.
    nodes: [i32; 3],
    /// The last column off the note, and its row.
    last_off: Option<(i32, f32)>,
}

/// PITCH's picture of `ctx` in `band`, onto `on`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
// Out of line: inlined into `ask_in`, which has no section of its own,
// its code would be outlined into bank 1.
#[inline(never)]
pub fn draw(on: &mut dyn Paint, band: Plot, ctx: &PictureCtx, _anim: &[f32; 6]) {
    let focus = ctx.focus;
    let axis = CentsAxis::of(band);
    let right = band.right() - 1_i32;
    let on_tones = ctx.tones.map(|tone| tone.on);
    let envs = ctx.tones.map(|tone| PitchEnv::of(&tone));
    let scaled = || scale_tones(ctx.sel, on_tones).filter_map(|tone| envs.get(tone.index()));
    let note_off = scaled()
        .map(|env| 1.25 * env.done())
        .fold(0.1_f32, f32::max);
    let release = scaled().map(|env| env.t3).fold(0.02_f32, f32::max);
    let time = TimeAxis {
        left: band.left,
        right: right - 6_i32,
        window: ZOOM.window(note_off + release * 1.05),
    };
    let lit = lit_stage(focus);
    let mut traces: [Option<Trace>; 4] = looks(ctx.sel, on_tones).map(|look| {
        let look = look?;
        let env = envs.get(look.tone.index()).copied()?;
        let nodes = [node(time, 0.0), node(time, env.t1), node(time, env.done())];
        let stage = lit.filter(|_| look.handles).and_then(|at| {
            let from = nodes.get(at).copied()?;
            let to = nodes.get(at + 1).copied()?;
            let bright = Stroke::new(look.color, Level::Full).wide(2);
            Some((
                from,
                to,
                if look.dark {
                    bright
                } else {
                    bright.glowing(Level::Glow)
                },
            ))
        });
        Some(Trace {
            look,
            env,
            curve: look.stroke(),
            stage,
            nodes,
            last_off: None,
        })
    });
    let off_x = px(time.x(note_off));
    for x in band.left..band.right() {
        let mut column = Column::new(band, x);
        if x <= time.right {
            if (x - band.left) % 2_i32 == 0_i32 {
                column.set(axis.mid, theme::FAINT);
            }
            if x == off_x {
                for y in (axis.top..=axis.base).step_by(3) {
                    column.set(y, theme::FAINT);
                }
            }
        }
        for trace in traces.iter_mut().flatten() {
            let y = if x <= time.right {
                row(axis, time, trace.env, x)
            } else {
                None
            };
            if let (Some(fill), Some(y)) = (trace.look.fill, y) {
                fill_between(&mut column, y, axis.mid, trace.look.color, fill);
            }
            trace.curve.at(&mut column, y);
            if let Some((from, to, stroke)) = &mut trace.stage {
                stroke.at(&mut column, y.filter(|_| *from <= x && x <= *to));
            }
            if let Some(y) = y.filter(|&y| (y - fx(axis.mid)).abs() > 0.0) {
                trace.last_off = Some((x, y));
            }
        }
        column.paint(on);
    }
    for &(cents, words) in TICKS.iter() {
        on.rect(band.left, px(axis.y(cents)), 3, 1, theme::MID);
        on.rect(band.left, px(axis.y(-cents)), 3, 1, theme::MID);
        let y = (px(axis.y(cents)) + 3_i32).max(band.top + 7_i32);
        on.label(words, band.left + 5_i32, y, theme::MID);
    }
    let mut reference: Option<(Look, PitchEnv, [i32; 5])> = None;
    let mut placed = [None; 4];
    for trace in traces.iter().flatten() {
        let look = trace.look;
        if look.handles {
            let start = time.x(note_off);
            let end = time.x(note_off + trace.env.t3).min(fx(right));
            let from = trace.env.release_from();
            // A release past the band's end has no ray to draw.
            if from != 0.0 && start < fx(right) {
                let level = if focus == 4 { Level::Full } else { Level::Line };
                let to = (px(end).max(px(start) + 1_i32), axis.mid);
                ray(
                    on,
                    (px(start), px(axis.y(from))),
                    to,
                    on_bg(look.color, level),
                    2,
                );
            }
            nodes(on, band, trace, (axis, time), lit);
            if focus == 0 {
                let y = px(axis.y(trace.env.cents(0.0)));
                disc(on, band, (trace.nodes[0], y), 2, look.color);
            }
            if reference.is_none() || look.picked {
                let [first, second, third] = trace.nodes;
                reference = Some((look, trace.env, [first, second, third, px(start), px(end)]));
            }
        }
        if let Some(end) = trace.last_off {
            tone_tag(on, band, (look.tone, look.color), end, None, &mut placed);
        }
    }
    if let Some((look, env, marks)) = reference {
        let lit = match focus {
            1 => Some(0),
            3 => Some(1),
            4 => Some(3),
            _ => None,
        };
        stage_labels(on, band, marks, lit, look.color);
        let depth = axis.y(env.depth);
        let near = axis.mid + if px(depth) <= axis.mid { 1_i32 } else { -1_i32 };
        let (low, high) = (px(depth).min(near), px(depth).max(near));
        let level = if focus == 5 { Level::Full } else { Level::Line };
        if high - low > 1_i32 {
            let ink = on_bg(look.color, level);
            on.rect(right - 3_i32, low + 1_i32, 3, high - low - 1_i32, ink);
        }
    }
    scale_bar(on, band, time, None);
}

/// Envelope `env`'s row at column `x`: `None` a column after it is
/// back on the note.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn row(axis: CentsAxis, time: TimeAxis, env: PitchEnv, x: i32) -> Option<f32> {
    let seconds = time.seconds_at(x);
    if seconds > env.done() && time.seconds_at(x - 1_i32) > env.done() {
        None
    } else {
        Some(axis.y(env.cents(seconds.min(env.done()))))
    }
}

/// The design's `disc`: a dot of radius `radius` at `at`, held inside
/// `band` (the first node sits on its left edge).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn disc(on: &mut dyn Paint, band: Plot, (x, y): (i32, i32), radius: i32, color: Rgb565) {
    for row in -radius..=radius {
        let reach = (0_i32..=radius)
            .rev()
            .find(|&dx| 5_i32 * (dx * dx + row * row) <= 5_i32 * radius * radius + 3_i32 * radius)
            .unwrap_or(0_i32);
        let row = (x - reach, y + row, 2_i32 * reach + 1_i32, 1_i32);
        super::amp::clipped(on, band, row, color);
    }
}

/// A tone's nodes, as envelope_from draws them: the lit stage's two big
/// and in its ink, the rest small.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn nodes(
    on: &mut dyn Paint,
    band: Plot,
    trace: &Trace,
    (axis, time): (CentsAxis, TimeAxis),
    lit: Option<usize>,
) {
    for (at, &x) in trace.nodes.iter().enumerate() {
        let y = row(axis, time, trace.env, x).unwrap_or(axis.y(0.0));
        let bright = lit.is_some_and(|stage| at == stage || at == stage + 1);
        let (radius, color) = if bright {
            (2_i32, trace.look.color)
        } else {
            (1_i32, theme::INK2)
        };
        disc(on, band, (x, px(y)), radius, color);
    }
}

/// T1, T2 and T3 under the base, each centred on its stage, pushed right
/// of the one before; the lit one in `color`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn stage_labels(
    on: &mut dyn Paint,
    band: Plot,
    marks: [i32; 5],
    lit: Option<usize>,
    color: Rgb565,
) {
    let mut right = -99_i32;
    let y = band.bottom() - 2_i32;
    for (at, word) in STAGES.iter().enumerate() {
        let (Some(&from), Some(&to)) = (marks.get(at), marks.get(at + 1)) else {
            continue;
        };
        if word.is_empty() {
            continue;
        }
        let width = super::common::label_width(word);
        let mut x = (from + to) / 2_i32 - width / 2_i32;
        x = x.max(right + 3_i32).max(band.left);
        x = x.min(band.right() - 1_i32 - width);
        let ink = if lit == Some(at) { color } else { theme::MID };
        on.label(word, x, y, ink);
        right = x + width;
    }
}
