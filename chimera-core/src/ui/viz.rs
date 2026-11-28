// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Direction A visualizations (ADR 0016): drawn as the main element with a
//! soft accent fill under a 1.5-px accent line (spec § Shared components);
//! drawn 2 px since the display has no anti-aliasing. No grid lines.

use crate::dsp::clampf;
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

use crate::dsp::algo::algorithms::Algorithm;
use crate::dsp::algo::plan::{OPS, blend};
use crate::dsp::modulator::{EnvSpeed, HoldPos};
use crate::scope::{self, SCOPE_LEN};
use crate::ui::alg_layout;
use crate::ui::draw;
use crate::ui::theme;

mod envelopes;
mod filter_plot;
mod mix;

pub use envelopes::{
    BAND_PLOT_TOP, MAX_STAGES, OP_D2_SECONDS, OP_ENV_LABELS, OP_LEVEL_OCTAVES, TAB_Y, envelope,
    envelope_from, func, func_shape, label_floor, op_env, stage_label_spans,
};
use filter_plot::filled_curve;
pub use filter_plot::{
    FILTER_PASS_Y, LED_X, LED_Y, ModMark, PLOT_BASE, PLOT_TOP, Response, filter, readout,
    response_y,
};
pub use mix::{
    FLOW_SEND_Y, FLOW_Y, FX_NODES, STRIP_H, STRIP_NUM_Y, STRIP_PAN_Y, STRIP_TOP, Strip,
    effects_flow, fx_curve, fx_strip, parts_overview, strip_x,
};

/// Columns of the viz band (x 12..=228).
pub const LIVE_COLS: usize = (theme::VIZ_RIGHT - theme::VIZ_LEFT + 1) as usize;

/// Live output as pixel offsets from the band's centre line, auto-scaled to
/// ±`VIZ_BAND_AMP` from the peak of the columns actually drawn (flat while
/// silent).
pub fn live_columns(buf: &[f32; SCOPE_LEN]) -> [i8; LIVE_COLS] {
    let peak = scope::peak(&buf[..LIVE_COLS]);
    let scale = if peak > scope::SOUNDING_PEAK {
        theme::VIZ_BAND_AMP as f32 / peak
    } else {
        0.0
    };
    core::array::from_fn(|i| libm::roundf(buf[i] * scale) as i8)
}

/// Cheap fingerprint of what `live_output` draws: the viz region redraws
/// only when it changes (a silent or frozen scope costs no SPI traffic).
pub fn live_key(buf: &[f32; SCOPE_LEN]) -> u32 {
    crate::ui::region::settings_key(&[&live_columns(buf).map(|c| c as u8)])
}

/// The page's live output as a filled waveform in the viz band.
pub fn live_output<D>(d: &mut D, buf: &[f32; SCOPE_LEN])
where
    D: DrawTarget<Color = Rgb565>,
{
    let mid = theme::VIZ_BAND_MID;
    let cols = live_columns(buf);
    let y = |i: usize| mid - cols[i] as i32;
    for (i, _) in cols.iter().enumerate() {
        let x = theme::VIZ_LEFT + i as i32;
        let (a, b) = if y(i) < mid {
            (y(i) + 1, mid)
        } else {
            (mid, y(i))
        };
        draw::fill_rect(d, x, a, 1, b - a, theme::ACCENT_SOFT);
    }
    // The line's extra row stays inside the band (152±24, +1 ≤ 185).
    for i in 1..cols.len() {
        let x = theme::VIZ_LEFT + i as i32;
        draw::thick_line(d, x - 1, y(i - 1), x, y(i), theme::ACCENT);
    }
}

/// The GR meter: a bar at the plot's right edge, lit down from the top,
/// full height at `GR_RANGE_DB`.
pub const GR_X: i32 = theme::VIZ_RIGHT - 6;
pub const GR_W: i32 = 6;
pub const GR_RANGE_DB: f32 = 24.0;

/// MST: the compressor's static curve at `thresh_db` and `ratio`, input and
/// output over −48..0 dB, the GR meter at `gr_db`, and under the curve
/// what moves it: `key`, KEY's choice (ADR 0303).
pub fn compressor<D>(d: &mut D, thresh_db: f32, ratio: f32, gr_db: f32, key: &str)
where
    D: DrawTarget<Color = Rgb565>,
{
    let (x0, x1) = (theme::VIZ_LEFT + 30, theme::VIZ_RIGHT - 30);
    let (w, h) = ((x1 - x0) as f32, (PLOT_BASE - PLOT_TOP) as f32);
    draw::line(d, x0, PLOT_BASE, x1, PLOT_TOP, theme::FAINT, 1);
    let out = |db: f32| {
        if db < thresh_db {
            db
        } else {
            thresh_db + (db - thresh_db) / ratio
        }
    };
    filled_curve(d, x0, x1, PLOT_BASE, |x| {
        let db = -48.0 + 48.0 * (x - x0) as f32 / w;
        PLOT_BASE - (h * (out(db) + 48.0) / 48.0) as i32
    });
    draw::text(d, &theme::FONT_LABEL, "IN", x1 + 4, PLOT_BASE, theme::MID);
    // Clear of KEY's hint on the status line above (private #1066).
    draw::text(
        d,
        &theme::FONT_LABEL,
        "OUT",
        x0 - 20,
        PLOT_TOP + 11,
        theme::MID,
    );
    let key_x = x1 - 4 - draw::text_width(&theme::FONT_LABEL, key, 0);
    draw::text(d, &theme::FONT_LABEL, key, key_x, PLOT_BASE - 4, theme::MID);
    let lit = (h * clampf(gr_db / GR_RANGE_DB, 0.0, 1.0) + 0.5) as i32;
    draw::fill_rect(d, GR_X, PLOT_TOP, GR_W, PLOT_BASE - PLOT_TOP, theme::FAINT);
    draw::fill_rect(d, GR_X, PLOT_TOP, GR_W, lit, theme::ACCENT);
}

/// The ALGO page: A's layout moving to B's with MORPH. A link is drawn in
/// MID once its blended weight reaches 0.5, FAINT below; an operator is a
/// filled carrier once its blended carrier gain reaches 0.5. Each of
/// `algo`'s operators that feeds back wears a loop (bank 2's
/// `notes::loops`, ADR 0298: closed, none).
pub fn algo_diagram<D>(
    d: &mut D,
    a: &Algorithm,
    b: &Algorithm,
    morph: f32,
    algo: &crate::dsp::algo::params::AlgoParams,
) where
    D: DrawTarget<Color = Rgb565>,
{
    let on = |bit: bool| if bit { 1.0 } else { 0.0 };
    let l = alg_layout::blend(&alg_layout::layout(a), &alg_layout::layout(b), morph);
    // The links drawn: the loops keep clear of them.
    let mut links = [0u8; OPS];
    for src in 0..OPS {
        for dst in 0..OPS {
            let bit = 1 << dst;
            let w = blend(
                on(a.mods[src] & bit != 0),
                on(b.mods[src] & bit != 0),
                morph,
            );
            if w > 0.0 {
                links[src] |= bit;
                let ((x0, y0), (x1, y1)) = (l.pos[src], l.pos[dst]);
                let c = if w >= 0.5 { theme::MID } else { theme::FAINT };
                draw::line(d, x0, y0, x1, y1, c, 1);
            }
        }
    }
    crate::bank2::ui_door(|u| {
        u.notes(crate::ui::notes::Ask::Loops {
            on: &mut crate::ui::tape_strip::On(d),
            algo,
            at: &l,
            links,
        })
    });
    for (op, &label) in crate::part::NUMERALS[1..=OPS].iter().enumerate() {
        let (x, y) = l.pos[op];
        let c = blend(
            on(a.carriers & (1 << op) != 0),
            on(b.carriers & (1 << op) != 0),
            morph,
        );
        if c >= 0.5 {
            draw::dot(d, x, y, l.r, theme::INK2);
            draw::text_center(
                d,
                &theme::FONT_LABEL_BOLD,
                label,
                x + 1,
                y + 4,
                theme::BG,
                0,
            );
        } else {
            draw::dot(d, x, y, l.r, theme::BG);
            draw::ring(d, x, y, l.r, theme::MID, 1);
            draw::text_center(d, &theme::FONT_LABEL, label, x + 1, y + 4, theme::MID, 0);
        }
    }
}

/// SPD's picture (the approved mockup): per ENV slot, its SPEED as three
/// pills and its HOLD POSITION's name; a type-B slot's column is faint.
pub fn env_speed<D>(d: &mut D, slots: [(bool, EnvSpeed, HoldPos); 3])
where
    D: DrawTarget<Color = Rgb565>,
{
    for (i, &(is_a, speed, hold)) in slots.iter().enumerate() {
        let x = theme::VIZ_LEFT + 4 + i as i32 * 74;
        let ink = if is_a { theme::MID } else { theme::FAINT };
        draw::text_center(
            d,
            &theme::FONT_LABEL,
            ["E1", "E2", "E3"][i],
            x + 30,
            50,
            ink,
            1,
        );
        for (k, name) in ["FAST", "MED", "SLOW"].iter().enumerate() {
            let y = 56 + k as i32 * 18;
            let lit = is_a && k == speed as usize;
            if lit {
                draw::pill(d, x + 6, y, 48, 14, theme::ACCENT);
            } else {
                draw::round_outline(d, x + 6, y, 48, 14, 7, theme::FAINT);
            }
            let c = if lit { theme::BG } else { ink };
            draw::text_center(d, &theme::FONT_LABEL_BOLD, name, x + 30, y + 10, c, 0);
        }
        let under = if is_a {
            ["OFF", "AHDSR", "GATE EXT"][hold as usize]
        } else {
            "RISE/FALL"
        };
        draw::text_center(d, &theme::FONT_LABEL, under, x + 30, 140, ink, 1);
    }
}
