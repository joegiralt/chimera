// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! FADE's picture (the glyph design's `G['FADE']`): L1 over L2 on the
//! LFO pages' window from note-on (the dotted rule), the faint cone each
//! fade-in. KEYTRIG ON is one sharp trace from the ring, every note in
//! phase; OFF a dimmer trace and a shaded band, where any note's start
//! phase may put it. Drawn with `lfo`'s columns.

use super::common::{Column, Level, Stroke, fx, looks, px, scale_bar};
use super::lfo::{
    Dest, Item, Lane, NAMES, Trace, axis, edge_words, lfo_of, lit_color, ring, run, trace_stroke,
};
use super::{PictureCtx, Plot};
use crate::ui::tape_strip::Paint;
use crate::ui::theme;

/// FADE's picture of `ctx` in `band`, onto `on`.
#[inline(never)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".text.12chimera_core2ui5prism.pic")
)]
pub fn draw(on: &mut dyn Paint, band: Plot, ctx: &PictureCtx, _anim: &[f32; 6]) {
    let axis = axis(band, ctx, band.left + 18_i32);
    let lane_h = fx(band.height) / 2.0;
    let shown = looks(ctx.sel, ctx.tones.map(|tone| tone.on));
    let mut items: [[Option<Item>; 4]; 2] = [[None; 4]; 2];
    let mut lanes = [Lane { mid: 0, half: 0.0 }; 2];
    for ((row, lane), which) in items.iter_mut().zip(lanes.iter_mut()).zip(0_usize..) {
        let at = if which == 0 { 0.5_f32 } else { 1.5_f32 };
        *lane = Lane {
            mid: px(fx(band.top) + lane_h * at),
            half: lane_h / 2.0 - 3.0,
        };
        let lit = ctx.focus / 2 == which;
        for (slot, look) in row.iter_mut().zip(shown.iter().flatten()) {
            let Some(lfo) = lfo_of(ctx, *look, which) else {
                continue;
            };
            let amp = Dest::ALL
                .iter()
                .map(|dest| dest.share(&lfo).abs())
                .fold(0.0_f32, f32::max);
            if amp == 0.0 && !look.picked {
                continue;
            }
            let opens = look.handles && amp > 0.0;
            let level = if lfo.key_trigger {
                look.level
            } else {
                dimmer(look.level)
            };
            let spread = if look.picked {
                Level::Fill
            } else {
                Level::Faint
            };
            *slot = Some(Item {
                look: *look,
                trace: Trace::of(&lfo, *look, which, 30),
                amp,
                lane: *lane,
                stroke: trace_stroke(*look, level, look.picked && lit && lfo.key_trigger),
                fill: None,
                cone: opens.then_some([Stroke::new(look.color, Level::Glow); 2]),
                phases: (opens && !lfo.key_trigger).then_some(spread),
                words: look.picked,
            });
        }
    }
    let rules = |column: &mut Column, x: i32| {
        if x == axis.left {
            for y in (band.top..band.bottom()).step_by(3) {
                column.set(y, theme::FAINT);
            }
        }
        if (x - axis.left) % 2_i32 == 0_i32 {
            for lane in &lanes {
                column.set(lane.mid, theme::FAINT);
            }
        }
    };
    run((on, band), axis, items.as_flattened_mut(), rules);
    for ((row, lane), which) in items.iter().zip(lanes.iter()).zip(0_usize..) {
        for item in row.iter().flatten() {
            let keyed = item.look.picked
                && lfo_of(ctx, item.look, which).is_some_and(|lfo| lfo.key_trigger);
            if keyed {
                ring(on, (axis.left, lane.mid), theme::INK2);
            }
            edge_words(on, axis, item);
        }
    }
    for ((name, lane), which) in NAMES.iter().zip(lanes.iter()).zip(0_usize..) {
        let color = if ctx.focus / 2 == which {
            lit_color(ctx)
        } else {
            theme::MID
        };
        on.label(name, band.left, lane.mid + 3_i32, color);
    }
    scale_bar(on, band, axis, None);
}

/// A KEYTRIG OFF trace's light: 60 % of the look's, on the five levels.
const fn dimmer(level: Level) -> Level {
    match level {
        Level::Full => Level::Line,
        Level::Line => Level::Glow,
        Level::Glow => Level::Fill,
        Level::Fill | Level::Faint => Level::Faint,
    }
}
