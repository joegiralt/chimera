// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::clampf;
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

use super::filter_plot::{PLOT_BASE, PLOT_TOP, filled_curve};
use crate::dsp::algo::env::{
    DECAY_OCTAVES, DECAY_OVER_ATTACK_OCTAVES, EnvRates, decay_seconds, effective, effective_release,
};
use crate::dsp::algo::math::log2;
use crate::dsp::algo::tx::d1l_level;
use crate::dsp::modulator::{EnvForm, Func, LfoForm};
use crate::ui::draw;
use crate::ui::theme;

/// Most stages `envelope` draws: A · H · D · S · R.
pub const MAX_STAGES: usize = 5;

/// Envelope: up to `MAX_STAGES` segments over proportional `widths`,
/// breakpoints at `heights` (0..1, one more than the widths), stage labels
/// below; segment `lit` (the one the focused slot edits) in the accent.
pub fn envelope<D>(d: &mut D, widths: &[f32], heights: &[f32], labels: &[&str], lit: Option<usize>)
where
    D: DrawTarget<Color = Rgb565>,
{
    envelope_from(d, PLOT_TOP, widths, heights, labels, lit);
}

/// Top of `envelope` in the viz band (`op_env`'s graph): clear of the band's
/// edge by a breakpoint dot.
pub const BAND_PLOT_TOP: i32 = theme::VIZ_BAND_TOP + 4;

/// `envelope` with its full level at `top`; the base line and labels stay
/// where they are, which fits the viz band too.
pub fn envelope_from<D>(
    d: &mut D,
    top: i32,
    widths: &[f32],
    heights: &[f32],
    labels: &[&str],
    lit: Option<usize>,
) where
    D: DrawTarget<Color = Rgb565>,
{
    let n = widths.len().min(MAX_STAGES);
    let base = PLOT_BASE - 8;
    let (x0, w, h) = (
        theme::VIZ_LEFT,
        (theme::VIZ_RIGHT - theme::VIZ_LEFT) as f32,
        (base - top) as f32,
    );
    let mut pts = [(0i32, 0i32); MAX_STAGES + 1];
    let mut cx = x0 as f32;
    for i in 0..=n {
        pts[i] = (cx as i32, base - (h * clampf(heights[i], 0.0, 1.0)) as i32);
        if i < n {
            cx += w * widths[i];
        }
    }
    let pts = &pts[..=n];
    let y_at = |x: i32| {
        let s = (0..n).find(|&s| x <= pts[s + 1].0).unwrap_or(n - 1);
        let ((xa, ya), (xb, yb)) = (pts[s], pts[s + 1]);
        if xb == xa {
            yb
        } else {
            ya + (yb - ya) * (x - xa) / (xb - xa)
        }
    };
    for x in x0..=pts[n].0 {
        draw::fill_rect(d, x, y_at(x) + 1, 1, base - y_at(x) - 1, theme::ACCENT_SOFT);
    }
    draw::fill_rect(d, x0, base, theme::VIZ_RIGHT - x0, 1, theme::FAINT);
    for s in 0..n {
        let ((xa, ya), (xb, yb)) = (pts[s], pts[s + 1]);
        if lit == Some(s) {
            draw::thick_line(d, xa, ya, xb, yb, theme::ACCENT);
        } else {
            draw::line(d, xa, ya, xb, yb, theme::INK2, 1);
        }
    }
    let mut xs = [0i32; MAX_STAGES + 1];
    for (x, p) in xs.iter_mut().zip(pts) {
        *x = p.0;
    }
    let labels = &labels[..n];
    for (s, span) in stage_label_spans(&xs[..=n], labels, lit).iter().enumerate() {
        if let Some((left, _)) = *span {
            let color = if lit == Some(s) {
                theme::ACCENT
            } else {
                theme::MID
            };
            draw::text_tracked(
                d,
                &theme::FONT_LABEL,
                labels[s],
                left,
                base + 14,
                color,
                theme::LABEL_TRACKING,
            );
        }
    }
    for (i, &(x, y)) in pts.iter().enumerate() {
        let on_lit = lit.is_some_and(|s| i == s || i == s + 1);
        draw::dot(d, x, y, 2, if on_lit { theme::ACCENT } else { theme::INK2 });
    }
}

/// Horizontal gap kept between two stage labels.
const STAGE_LABEL_GAP: i32 = 2;

/// The least width, in the units of `rest` (the other stages' widths
/// summed), that gives a stage room for `label` and the gaps either side.
pub fn label_floor(label: &str, rest: f32) -> f32 {
    let m = (draw::text_width(&theme::FONT_LABEL, label, theme::LABEL_TRACKING)
        + 2
        + 2 * STAGE_LABEL_GAP
        + 2) as f32;
    m * rest / ((theme::VIZ_RIGHT - theme::VIZ_LEFT) as f32 - m)
}

/// The operator envelope's stage labels, one per `op_env` width.
pub const OP_ENV_LABELS: [&str; 4] = ["A", "D1", "D2", "R"];

/// D2 runs while the key is held, so like the amp's sustain it gets a set
/// weight beside the other stages' widths rather than a time; how far D2R
/// sinks it is read over `OP_D2_SECONDS`.
const OP_D2_WIDTH: f32 = 0.3;
pub const OP_D2_SECONDS: f32 = 1.0;
/// The graph's level axis: 48 dB, D1L's own range (3 dB a step), so D1L 1
/// sits near the floor.
pub const OP_LEVEL_OCTAVES: f32 = 8.0;

/// An operator envelope (key scaling aside) as `envelope`'s widths and
/// heights: A · D1 · D2 · R. Each stage's width is the log of its own DSP
/// time (`env`'s law, `t = K * 2^(-rate/4)`, in closed form), placed
/// between the fastest attack and the slowest stage that can occur, a fall
/// down the whole axis at effective rate 2; a rate 0 holds, so its stage
/// is full width. Levels are in dB (`OP_LEVEL_OCTAVES`), the axis the
/// decays fall straight along. A keeps the amp's least width; D1 and R
/// widen to fit their labels; all are then scaled to fill the plot.
pub fn op_env(r: EnvRates) -> ([f32; 4], [f32; 5]) {
    // Octaves of time above the fastest attack (effective rate 63).
    let attack = |rate: u8| (63 - rate) as f32 / 4.0;
    // A fall of `by` heights at `rate`: a full decay's time, scaled.
    let fall = |rate: u8, by: f32| {
        attack(rate) + DECAY_OVER_ATTACK_OCTAVES + log2(by * OP_LEVEL_OCTAVES / DECAY_OCTAVES)
    };
    let span = |oct: f32| clampf(oct / fall(2, 1.0), 0.0, 1.0);
    let (ar, d1r, d2r) = (effective(r.ar, 0), effective(r.d1r, 0), effective(r.d2r, 0));
    let l = d1l_level(r.d1l);
    // D1R 0 holds D1, unless D1L 15 meets it at once and D2 runs (`OpEnv`).
    let d1_holds = d1r == 0 && l < 1.0;
    let peak = if ar == 0 { 0.0 } else { 1.0 };
    let knee = if d1_holds {
        peak
    } else if l > 0.0 {
        clampf(1.0 + log2(l) / OP_LEVEL_OCTAVES, 0.0, peak)
    } else {
        0.0
    };
    let end = if d1_holds || d2r == 0 {
        knee
    } else {
        let per_height = decay_seconds(d2r) * OP_LEVEL_OCTAVES / DECAY_OCTAVES;
        (knee - OP_D2_SECONDS / per_height).max(0.0)
    };
    let a = if ar == 0 { 1.0 } else { span(attack(ar)) }.max(0.02);
    let d1 = if d1_holds {
        1.0
    } else {
        span(fall(d1r, peak - knee))
    };
    let rel = span(fall(effective_release(r.rr, 0), end)).max(0.02);
    let d1 = d1.max(label_floor("D1", a + OP_D2_WIDTH + rel));
    let rel = rel.max(label_floor("R", a + d1 + OP_D2_WIDTH));
    let total = a + d1 + OP_D2_WIDTH + rel;
    (
        [a / total, d1 / total, OP_D2_WIDTH / total, rel / total],
        [0.0, peak, knee, end, 0.0],
    )
}

/// Where each stage label of `envelope` goes, as `(left, right)` columns
/// (inclusive), centred under its segment `xs[s]..xs[s + 1]`; `None` = left
/// out. The lit stage's label is always drawn. Any other is drawn only when
/// it fits its own segment and keeps `STAGE_LABEL_GAP` from every label
/// already placed (the lit one first), so no two labels ever touch.
pub fn stage_label_spans(
    xs: &[i32],
    labels: &[&str],
    lit: Option<usize>,
) -> [Option<(i32, i32)>; MAX_STAGES] {
    let n = labels.len().min(MAX_STAGES);
    let span = |s: usize| {
        let w = draw::text_width(&theme::FONT_LABEL, labels[s], theme::LABEL_TRACKING);
        let left = (xs[s] + xs[s + 1]) / 2 - w / 2;
        (w, (left, left + w - 1))
    };
    let mut spans = [None; MAX_STAGES];
    if let Some(s) = lit.filter(|&s| s < n) {
        spans[s] = Some(span(s).1);
    }
    for s in (0..n).filter(|&s| lit != Some(s)) {
        let (w, (l, r)) = span(s);
        let fits = w + 2 <= xs[s + 1] - xs[s];
        let clear = spans
            .iter()
            .flatten()
            .all(|&(pl, pr)| r + STAGE_LABEL_GAP < pl || pr + STAGE_LABEL_GAP < l);
        if fits && clear {
            spans[s] = Some((l, r));
        }
    }
    spans
}

/// Envelope B's shape for the viz: 0..1 across `t` (0..1). ENV: one
/// rise-and-fall (AHR holds a quarter; CYCLE twice); LFO: three cycles, or
/// a fixed walk for LFV; BURST: eight pulses under the burst.
pub fn func_shape(f: Func, rise: f32, fall: f32, shape: f32, t: f32) -> f32 {
    use crate::dsp::modulator::law::{B_TIME, curve, shape_w, tilt};
    let frac = |x: f32| x - (x as u32) as f32;
    match f {
        Func::Env(e) => {
            let (cycles, hold) = match e {
                EnvForm::Cycle => (2.0, 0.0),
                EnvForm::Ahr => (1.0, 0.25),
                EnvForm::Ad => (1.0, 0.0),
            };
            let x = frac(t * cycles);
            let (tr, tf) = (B_TIME.at(rise), B_TIME.at(fall));
            let r = tr / (tr + tf) * (1.0 - hold);
            let w = shape_w(shape);
            if x < r {
                curve(x / r, w)
            } else if x < r + hold {
                1.0
            } else {
                1.0 - curve((x - r - hold) / (1.0 - r - hold), w)
            }
        }
        Func::Lfo(LfoForm::Lfv) => {
            const WALK: [f32; 9] = [0.0, 0.7, -0.4, 0.9, -0.8, 0.3, -0.2, 0.6, -0.5];
            let x = t * 8.0;
            let k = (x as usize).min(7);
            let u = x - k as f32;
            let at = |i: usize| 0.5 + 0.5 * clampf(WALK[i] * fall.max(0.2), -1.0, 1.0);
            let lin = at(k) + (at(k + 1) - at(k)) * u;
            // SLEW rounds each corner toward the segment's middle.
            let mid = 0.5 * (at(k) + at(k + 1));
            lin + (mid - lin) * shape * (1.0 - (2.0 * u - 1.0).abs())
        }
        Func::Lfo(_) => tilt(frac(t * 3.0 + fall), shape),
        Func::Burst(e) => {
            let p = frac(t * 8.0);
            let pulse = if e == EnvForm::Cycle {
                tilt(p, shape)
            } else {
                let m = 1.0 - (2.0 * shape - 1.0).abs();
                let square = if p < 0.5 { 1.0 } else { 0.0 };
                (1.0 - m) * square + m * (0.5 - 0.5 * libm::cosf(core::f32::consts::TAU * p))
            };
            tilt(t, shape) * pulse
        }
    }
}

/// The B tabs' baseline, above the curve.
pub const TAB_Y: i32 = 48;

/// B's viz: ENV · LFO · BURST tabs (MODE lit), then the shape, filled.
pub fn func<D>(d: &mut D, f: Func, rise: f32, fall: f32, shape: f32)
where
    D: DrawTarget<Color = Rgb565>,
{
    for (i, name) in ["ENV", "LFO", "BURST"].iter().enumerate() {
        let x = theme::VIZ_LEFT + i as i32 * 52;
        let on = i == f.mode() as usize;
        if on {
            draw::pill(d, x, TAB_Y - 11, 46, 14, theme::ACCENT);
        } else {
            draw::round_outline(d, x, TAB_Y - 11, 46, 14, 7, theme::FAINT);
        }
        let color = if on { theme::BG } else { theme::MID };
        draw::text_center(d, &theme::FONT_LABEL_BOLD, name, x + 23, TAB_Y, color, 0);
    }
    let top = TAB_Y + 8;
    let (w, h) = (
        (theme::VIZ_RIGHT - theme::VIZ_LEFT) as f32,
        (PLOT_BASE - top) as f32,
    );
    let y = |x: i32| {
        let t = (x - theme::VIZ_LEFT) as f32 / w;
        PLOT_BASE - (h * clampf(func_shape(f, rise, fall, shape, t), 0.0, 1.0)) as i32
    };
    filled_curve(d, theme::VIZ_LEFT, theme::VIZ_RIGHT, PLOT_BASE, y);
}
