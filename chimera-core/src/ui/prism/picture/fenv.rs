// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! F.ENV's picture (the glyph design's `G['F.ENV']`): the layered note's
//! brightness in time. Each tone's cutoff on the log-Hz axis, CUTOFF at
//! velocity 100 to its peak, sustain and release, with AMP's handles and
//! lit stage; under it (over it for HP, about it for BP) the open band,
//! lit by how loud the tone is then, so a tone gone quiet, or a negative
//! depth that closes the filter, reads dark.

use core::fmt::Write;

use embedded_graphics::pixelcolor::Rgb565;

use super::amp::{
    AmpEnv, DEPTH, Envelope, HZ_WORDS, Handles, OCT_UNIT, OFF, Stages, Tail, edited, fill, shade,
    signed, stage_labels, tone_gain, window,
};
use super::common::{
    Column, HzAxis, Level, Look, Stroke, TimeAxis, Zoom, chevron, db, fx, label_width, looks, px,
    scale_bar, tone_tag,
};
use super::home::body;
use super::{PictureCtx, Plot, ToneLook};
use crate::dsp::prism::svf::FilterMode;
use crate::ui::fmt::FmtBuf;
use crate::ui::prism::ToneSel;
use crate::ui::tape_strip::Paint;
use crate::ui::theme;

/// F.ENV's window, kept between frames for its hysteresis.
static ZOOM: Zoom = Zoom::new();

/// A tone below this, dB, has gone quiet: its curve ends.
const QUIET_DB: f32 = -60.0;

/// The Hz axis's marks: 100 Hz, 1 kHz, 10 kHz (`HZ_WORDS` on the tall
/// band).
static HZ_MARKS: [f32; 3] = [100.0, 1_000.0, 10_000.0];

/// The open band's light at `level_db`: brighter the louder the tone,
/// none below −48 dB.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
fn loudness(level_db: f32) -> f32 {
    if level_db > -6.0 {
        0.24
    } else if level_db > -12.0 {
        0.16
    } else if level_db > -24.0 {
        0.08
    } else if level_db > -48.0 {
        0.04
    } else {
        0.0
    }
}

/// Tone `look`'s cutoff at envelope level `env` and velocity `velocity`
/// on `note` (tone.rs's `cutoff_hz`): CUTOFF moved by F.ENV, F.VEL and
/// KEYF in octaves.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn cutoff_at(look: &ToneLook, env: f32, (velocity, note): (u8, u8)) -> f32 {
    let tone = &look.tone;
    let octaves = env * f32::from(tone.filter_env) / 20.0
        + f32::from(velocity) / 127.0 * f32::from(tone.filter_vel) / 20.0
        + f32::from(tone.filter_key) / 100.0 * (f32::from(note) - 60.0) / 12.0;
    tone.cutoff * libm::exp2f(octaves)
}

/// One tone on F.ENV, a column at a time.
struct Layer {
    look: Look,
    tone: ToneLook,
    amp: AmpEnv,
    filter: Stages,
    /// Its gain at the note, velocity 100.
    gain: f32,
    stroke: Stroke,
    /// It has sounded: once quiet after that, its curve ends.
    sounded: bool,
    handles: Option<Handles>,
    /// The last column the curve is drawn on.
    tail: Tail,
    edge: Option<f32>,
}

impl Layer {
    /// The curve's row `seconds` in, `None` once it has gone quiet, and
    /// the tone's level then, dB.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
    )]
    fn at(
        &mut self,
        hz: HzAxis,
        (note_off, seconds): (f32, f32),
        note: (u8, u8),
    ) -> (Option<f32>, f32) {
        let level_db = db(self.gain * self.amp.at(note_off, seconds));
        if level_db > QUIET_DB {
            self.sounded = true;
        } else if self.sounded {
            return (None, level_db);
        }
        let env = self.filter.level(note_off, seconds);
        (Some(hz.at(cutoff_at(&self.tone, env, note))), level_db)
    }
}

/// F.ENV's picture of `ctx` in `band`, onto `on`.
/// Out of line, in its own section: inlined into `band`'s caller, the
/// machine outliner would share its calls from bank 1 (ADR 0175).
#[inline(never)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn draw(on: &mut dyn Paint, band: Plot, ctx: &PictureCtx, _anim: &[f32; 6]) {
    let band = body(band);
    let lit = Some(ctx.focus).filter(|&stage| stage < 4);
    let note = (ctx.reference.velocity, ctx.reference.note);
    let last_row = band.bottom() - 1_i32;
    let (top, base) = (band.top + 2_i32, last_row - 12_i32);
    let hz = HzAxis {
        low: base,
        high: top,
    };
    let octave = libm::fabsf(hz.octave());
    let (note_off, window) = window(ctx, &ZOOM, Envelope::Filter);
    let time = TimeAxis {
        left: band.left,
        right: band.right() - 1_i32,
        window,
    };
    let mut layers = looks(ctx.sel, ctx.tones.map(|look| look.on)).map(|look| {
        let look = look?;
        let tone = *ctx.tones.get(look.tone.index())?;
        let filter = Stages::of(tone.mods.filter_env);
        let handles = (look.handles && tone.tone.filter != FilterMode::Off)
            .then(|| Handles::new(time, filter.handles(note_off), lit, &look));
        Some(Layer {
            look,
            tone,
            amp: AmpEnv::of(&tone.tone),
            filter,
            gain: tone_gain(&tone.tone, note.0, note.1),
            stroke: if look.dark {
                Stroke::new(shade(theme::MID, 0.8), Level::Full).dotted(2)
            } else {
                look.stroke()
            },
            sounded: false,
            handles,
            tail: Tail::default(),
            edge: None,
        })
    });
    let shaded = ctx.sel != ToneSel::All;
    let off_x = px(time.x(note_off));
    for x in time.left..=time.right {
        let seconds = time.seconds_at(x);
        let mut column = Column::new(band, x);
        column.set(base, theme::FAINT);
        if x == off_x {
            super::amp::note_off_line(&mut column, (top, base));
        }
        for slot in &mut layers {
            let Some(layer) = slot else { continue };
            let mode = layer.tone.tone.filter;
            if mode == FilterMode::Off {
                if (x - time.left) % 3_i32 == 0_i32 {
                    column.set(top, layer.look.color);
                }
                continue;
            }
            let (y, level_db) = layer.at(hz, (note_off, seconds), note);
            if let (Some(y), false, true) = (y, layer.look.dark, shaded) {
                let share = if layer.look.picked { 1.0 } else { 0.6 };
                let light = shade(layer.look.color, loudness(level_db) * share);
                let (from, to) = match mode {
                    FilterMode::Hp => (fx(top - 1_i32), y),
                    FilterMode::Bp => (y - octave / 2.0, y + octave / 2.0),
                    FilterMode::Lp | FilterMode::Off => (y, fx(base)),
                };
                fill(&mut column, (from, to), light);
            }
            layer.stroke.at(&mut column, y);
            if let Some(handles) = &mut layer.handles {
                handles.at(&mut column, x, y);
            }
            if let Some(y) = y {
                layer.tail.0 = Some((x, y));
            }
            layer.edge = y;
        }
        column.paint(on);
    }
    for (&mark, &word) in HZ_MARKS.iter().zip(HZ_WORDS.iter()) {
        let y = px(hz.at(mark));
        on.rect(band.left, y, 3, 1, theme::MID);
        if band.tall() {
            // Above its tick, a row clear: beside it the tick reads as a minus.
            on.label(word, band.left + 5_i32, y - 1_i32, theme::MID);
        }
    }
    let mut reference: Option<(Rgb565, [i32; 5])> = None;
    let mut placed = [None; 4];
    for slot in &layers {
        let Some(layer) = slot else { continue };
        let color = layer.look.color;
        if layer.tone.tone.filter == FilterMode::Off {
            let at = (time.right - 30_i32, fx(top + 4_i32));
            tone_tag(
                on,
                band,
                (layer.look.tone, color),
                at,
                Some(OFF),
                &mut placed,
            );
            continue;
        }
        if let Some(y) = layer.edge {
            chevron(on, (time.right, px(y)), color);
        }
        if let Some(handles) = &layer.handles {
            handles.draw(on, band, color);
            if reference.is_none() || layer.look.picked {
                reference = Some((color, handles.xs));
            }
        }
        if let Some((x, y)) = layer.tail.0 {
            let tone = (layer.look.tone, color);
            tone_tag(on, band, tone, (x, y - 4.0), None, &mut placed);
        }
    }
    let mut words = FmtBuf::new();
    if ctx.sel != ToneSel::All {
        words.write_str(DEPTH).ok();
        let depth = f32::from(edited(ctx).tone.filter_env) / 20.0;
        signed(&mut words, depth, 2, OCT_UNIT);
    }
    let width = if words.as_str().is_empty() {
        0_i32
    } else {
        let width = label_width(words.as_str());
        on.label(
            words.as_str(),
            band.right() - width,
            last_row - 1_i32,
            theme::MID,
        );
        width
    };
    if let Some((color, xs)) = reference {
        let limit = band.right() - width - 6_i32;
        stage_labels(on, band, (xs, lit), (last_row - 1_i32, limit), color);
    }
    scale_bar(on, band, time, None);
}
