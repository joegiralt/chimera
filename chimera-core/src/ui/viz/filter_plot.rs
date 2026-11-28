// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::clampf;
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

use crate::ui::draw;
use crate::ui::theme;

/// BigViz plot area: curves between `PLOT_TOP` and `PLOT_BASE`.
pub const PLOT_TOP: i32 = 40;
pub const PLOT_BASE: i32 = 170;
/// Filter pass band (the mockup's 0 dB line); resonance peaks above it.
pub const FILTER_PASS_Y: i32 = 72;
/// The response's dB scale: the pass line to the base is 48 dB.
const PX_PER_DB: f32 = (PLOT_BASE - FILTER_PASS_Y) as f32 / 48.0;
/// The LEVEL LED in the FLT viz's top-right corner.
pub const LED_X: i32 = theme::VIZ_RIGHT - 4;
pub const LED_Y: i32 = PLOT_TOP + 4;

/// The shape the viz draws for a kind's mode (spec § 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Response {
    /// CLEAN LP2 and DIRTY LP2: `1/(s² + ks + 1)`.
    Low,
    /// CLEAN LP4: two such stages, the second at `clean_k2`.
    Low24,
    /// LP1: `(1 + s)/(s² + ks + 1)`, half the low-pass's roll-off.
    Lp1,
    /// HP2 (DIRTY): `s²/(s² + ks + 1)`.
    High,
    /// CLEAN HP4.
    High24,
    /// CLEAN BP2: `2s/(s² + ks + 1)`, BP4 the cascade.
    Band,
    Band24,
    /// DIRTY BP2: `s/(s² + qs + 1)`, no boost.
    DirtyBand,
    /// DIRTY's NOTCH1: `(1 + s²)/(s² + qs + 1)`, a zero at FREQ.
    Notch,
    /// CLEAN's NOTCH1: `(1 + s²/4)/(s² + ks + 1)`, a zero at 2 × FREQ and
    /// the treble 12 dB down.
    Notch2x,
    /// NOTCH2: notches at 0.414 × and 2.414 × FREQ, Q raising the peak
    /// between them.
    DoubleNotch,
    /// The 2040's LP4 and LADDER's LP4: `1/((1 + s)⁴ + k)`, the pass band
    /// lowered by `1/(1 + k)` as RES rises.
    K2040,
    /// The 2040 on VOICE EXP: LP4 under its make-up gain `1 + m(k)`, the
    /// pass band lowered by about half as much (ADR 0191).
    K2040Exp,
    /// LADDER's LP2, BP2, BP4 and HP4: LP4's denominator, each mode's
    /// numerator and gain (ADR 0104).
    LadderLp2,
    LadderBp2,
    LadderBp4,
    LadderHp4,
    /// SEM's MODE output, `(1 − m) + m·s²` over `s² + ks + 1`: LP, the
    /// notch at `√((1 − m)/m)` × FREQ, HP (ADR 0192); `m` in 64ths.
    SemMode(u8),
    /// SEM's BANDPASS, `s/(s² + ks + 1)`: 1/k at FREQ.
    SemBand,
}

impl Response {
    /// `of`, with the 2040's VOICE: EXP draws its make-up gain.
    pub fn of_voice(
        kind: crate::dsp::filter::FilterKind,
        m: crate::dsp::filter::FilterMode,
        voice: crate::dsp::filter::K2040Voice,
    ) -> Self {
        match Self::of(kind, m) {
            Response::K2040 if kind == crate::dsp::filter::FilterKind::K2040 && voice.make_up() => {
                Response::K2040Exp
            }
            r => r,
        }
    }

    /// SEM's output `mode` at MODE `morph` (0..1).
    pub fn sem(mode: crate::dsp::filter::FilterMode, morph: f32) -> Self {
        match mode {
            crate::dsp::filter::FilterMode::Bp12 => Response::SemBand,
            _ => Response::SemMode((clampf(morph, 0.0, 1.0) * 64.0 + 0.5) as u8),
        }
    }

    pub fn of(kind: crate::dsp::filter::FilterKind, m: crate::dsp::filter::FilterMode) -> Self {
        use crate::dsp::filter::{FilterKind as K, FilterMode as M};
        match (kind, m) {
            (K::Svf, M::Lp6) => Response::Lp1,
            (K::Svf, M::Hp24 | M::Hp12) => Response::High24,
            (K::Svf, M::Bp12) => Response::Band,
            (K::Svf, M::Bp24) => Response::Band24,
            (K::Svf, M::Notch) => Response::Notch2x,
            (K::Svf, M::Phaser) => Response::DoubleNotch,
            (K::Svf, M::Lp12) => Response::Low,
            (K::Svf, M::Lp24) => Response::Low24,
            (K::K2040, _) => Response::K2040,
            // DIRTY's NOTCH1 notches at FREQ (spec § 5).
            (K::Dirty, M::Notch) => Response::Notch,
            (K::Dirty, M::Bp12 | M::Bp24) => Response::DirtyBand,
            (K::Dirty, M::Hp12 | M::Hp24) => Response::High,
            (K::Dirty, _) => Response::Low,
            // LADDER keeps the loop's bass loss and its mode gains (ADR 0104).
            (K::Ladder, M::Bp12) => Response::LadderBp2,
            (K::Ladder, M::Bp24) => Response::LadderBp4,
            (K::Ladder, M::Hp24 | M::Hp12) => Response::LadderHp4,
            (K::Ladder, M::Lp12) => Response::LadderLp2,
            (K::Ladder, _) => Response::K2040,
            (K::Sem, m) => Response::sem(m, 0.0),
        }
    }
}

/// 0..1: how far into a notch drawn at `at` column `t` is (cos-shaped,
/// a twelfth of the plot each side).
fn dip(t: f32, at: f32) -> f32 {
    let d = ((t - at) * 6.0).abs();
    if d < 0.5 {
        0.5 + 0.5 * libm::cosf(d * 2.0 * core::f32::consts::PI)
    } else {
        0.0
    }
}

/// The lowest FREQ column the curve is drawn for (a FREQ of 0 would put
/// every column at infinity).
const MIN_CUTOFF: f32 = 0.01;

/// A 2-pole denominator's `|s² + ks + 1|²` at `s = jw`.
fn den2(w: f32, k: f32) -> f32 {
    let a = 1.0 - w * w;
    a * a + k * k * w * w
}

/// The 4-pole's `|(1 + s)⁴ + k|²` at `s = jw`.
fn den4(w: f32, k: f32) -> f32 {
    let w2 = w * w;
    let re = 1.0 - 6.0 * w2 + w2 * w2 + k;
    let im = 4.0 * w * (1.0 - w2);
    re * re + im * im
}

/// The response's gain in dB at `w` × FREQ, from the filter's own transfer
/// function (the analog prototype of the coefficients in `dsp::filter`; the
/// TPT and Chamberlin forms follow it to a fraction of a dB below a few kHz).
/// NOTCH2 is drawn by `response_y`'s schematic instead.
fn mag_db(r: Response, w: f32, reso: f32) -> f32 {
    use crate::dsp::filter::{FilterMode as M, clean, ladder};
    let k = clean::clean_k(reso);
    let k2 = clean::clean_k2(k);
    let (w2, k4) = (w * w, crate::dsp::filter::k2040::k2040_k(reso));
    // |H|² as numerator over denominator.
    let (num, den) = match r {
        Response::Low => (1.0, den2(w, k)),
        Response::Low24 => (1.0, den2(w, k) * den2(w, k2)),
        Response::Lp1 => (1.0 + w2, den2(w, k)),
        Response::High => (w2 * w2, den2(w, k)),
        Response::High24 => (w2 * w2 * w2 * w2, den2(w, k) * den2(w, k2)),
        Response::Band => (4.0 * w2, den2(w, k)),
        Response::Band24 => (4.0 * w2 * w2, den2(w, k) * den2(w, k2)),
        Response::DirtyBand => (w2, den2(w, k)),
        Response::Notch => ((1.0 - w2) * (1.0 - w2), den2(w, k)),
        Response::Notch2x => {
            let z = 1.0 - 0.25 * w2;
            (z * z, den2(w, k))
        }
        Response::K2040 => (1.0, den4(w, k4)),
        Response::K2040Exp => {
            let up = crate::dsp::filter::k2040::make_up(k4);
            (up * up, den4(w, k4))
        }
        Response::LadderLp2 | Response::LadderBp2 | Response::LadderBp4 | Response::LadderHp4 => {
            let (m, n) = match r {
                Response::LadderLp2 => (M::Lp12, (1.0 + w2) * (1.0 + w2)),
                Response::LadderBp2 => (M::Bp12, w2 * (1.0 + w2) * (1.0 + w2)),
                Response::LadderBp4 => (M::Bp24, w2 * w2),
                _ => (M::Hp24, w2 * w2 * w2 * w2),
            };
            let g = ladder::mode_gain(m, k4);
            (g * g * n, den4(w, k4))
        }
        Response::SemMode(q) => {
            let m = f32::from(q) * (1.0 / 64.0);
            let z = (1.0 - m) - m * w2;
            (z * z, den2(w, crate::dsp::filter::sem::sem_k_tap(reso)))
        }
        Response::SemBand => (w2, den2(w, crate::dsp::filter::sem::sem_k_tap(reso))),
        Response::DoubleNotch => return 0.0,
    };
    // A ring at the onset is off the plot, not infinite.
    10.0 * libm::log10f(num.max(1e-12) / den.max(1e-6))
}

/// The curve's y at column `t` (0..1 across the plot) for `cutoff` and
/// `reso`. The plot is linear in Hz, so k × FREQ sits at k × `cutoff`; the
/// transfer-function responses are drawn at their real gain, 2.04 px a dB
/// below the pass line, and clamp at the plot's edges. Only NOTCH2's pair of
/// notches is schematic. CLEAN's output trim (its RES 1 level) is not drawn:
/// the pass band stays on the 0 dB line.
pub fn response_y(t: f32, cutoff: f32, reso: f32, r: Response) -> i32 {
    let span = (PLOT_BASE - FILTER_PASS_Y) as f32;
    let peak_h = (FILTER_PASS_Y - PLOT_TOP) as f32;
    // `h` px down at FREQ (up if negative), in a notch's shape.
    let bump = |h: f32| h * dip(t, cutoff);
    let y = match r {
        Response::DoubleNotch => {
            let n = dip(t, 0.414 * cutoff).max(dip(t, 2.414 * cutoff));
            FILTER_PASS_Y as f32 - bump(peak_h * reso) * (1.0 - n) + span * n
        }
        _ => FILTER_PASS_Y as f32 - mag_db(r, t / cutoff.max(MIN_CUTOFF), reso) * PX_PER_DB,
    };
    (y as i32).clamp(PLOT_TOP, PLOT_BASE)
}

/// Columns `x0..=x1`: soft fill from the curve point `y(x)` down to `base`,
/// then the curve as an accent line (2 px: see the module doc comment).
pub(super) fn filled_curve<D>(d: &mut D, x0: i32, x1: i32, base: i32, y: impl Fn(i32) -> i32)
where
    D: DrawTarget<Color = Rgb565>,
{
    for x in x0..=x1 {
        draw::fill_rect(d, x, y(x) + 1, 1, base - y(x) - 1, theme::ACCENT_SOFT);
    }
    for x in x0 + 1..=x1 {
        draw::thick_line(d, x - 1, y(x - 1), x, y(x), theme::ACCENT);
    }
}

/// The touched value riding on a viz: label above, value in the readout
/// face, to the right of `x` (or its left, when it would not fit). Placed
/// above the highest point `curve` reaches across the text's own columns —
/// clear of the curve, not just of the anchor — or, when the curve is too
/// close to `PLOT_TOP` to fit the block above it, below the curve's lowest
/// point there instead, inside the fill.
pub fn readout<D>(d: &mut D, x: i32, curve: impl Fn(i32) -> i32, label: &str, value: &str)
where
    D: DrawTarget<Color = Rgb565>,
{
    // Measured glyph extents relative to each line's own baseline
    // (FONT_LABEL, FONT_READOUT): the label's ink spans baseline-8..baseline;
    // the value's spans baseline-21..baseline-1. The value sits on `vy`; the
    // label sits `LABEL_RISE` above it.
    const LABEL_RISE: i32 = 24;
    const BLOCK_TOP: i32 = LABEL_RISE + 8;
    const GAP: i32 = 3;

    let w = draw::text_width(&theme::FONT_READOUT, value, 0).max(draw::text_width(
        &theme::FONT_LABEL,
        label,
        theme::LABEL_TRACKING,
    ));
    let left = if x + 8 + w <= theme::VIZ_RIGHT {
        x + 8
    } else {
        x - 8 - w
    };

    // The curve's highest and lowest point across the columns the text will
    // actually occupy — not just at the anchor, which can be far from flat
    // this close to a resonant peak.
    let (lo, hi) = (left.max(theme::VIZ_LEFT), (left + w).min(theme::VIZ_RIGHT));
    let (mut top, mut bottom) = (curve(lo), curve(lo));
    for cx in lo..=hi {
        let cy = curve(cx);
        top = top.min(cy);
        bottom = bottom.max(cy);
    }
    let bottom = bottom + 1; // the curve's 2-px accent line draws one row below `y(x)` too

    let vy = if top - GAP - BLOCK_TOP >= PLOT_TOP {
        top - GAP
    } else {
        bottom + GAP + BLOCK_TOP
    };
    let vy = vy.clamp(PLOT_TOP + BLOCK_TOP, PLOT_BASE - 2);

    draw::text_tracked(
        d,
        &theme::FONT_LABEL,
        label,
        left + 1,
        vy - LABEL_RISE,
        theme::MID,
        theme::LABEL_TRACKING,
    );
    draw::text(d, &theme::FONT_READOUT, value, left, vy, theme::INK);
}

/// Filter: response with a soft fill, a faint pass-band line, and a marker
/// at the cutoff carrying `readout` (the focused slot's label and value).
pub fn filter<D>(
    d: &mut D,
    cutoff: f32,
    reso: f32,
    response: Response,
    readout_text: Option<(&str, &str)>,
) where
    D: DrawTarget<Color = Rgb565>,
{
    let w = (theme::VIZ_RIGHT - theme::VIZ_LEFT) as f32;
    let y = |x: i32| response_y((x - theme::VIZ_LEFT) as f32 / w, cutoff, reso, response);
    filled_curve(d, theme::VIZ_LEFT, theme::VIZ_RIGHT, PLOT_BASE, y);
    draw::fill_rect(
        d,
        theme::VIZ_LEFT,
        FILTER_PASS_Y,
        theme::VIZ_RIGHT - theme::VIZ_LEFT,
        1,
        theme::FAINT,
    );
    let mx = theme::VIZ_LEFT + (w * clampf(cutoff, 0.0, 1.0)) as i32;
    let my = y(mx);
    let mut dy = my + 6;
    while dy < PLOT_BASE {
        draw::fill_rect(d, mx, dy, 1, 2.min(PLOT_BASE - dy), theme::INK);
        dy += 5;
    }
    draw::dot(d, mx, my, 4, theme::INK);
    if let Some((label, value)) = readout_text {
        readout(d, mx, y, label, value);
    }
}

/// Where modulation moves the filter from its set value, in pixels: the
/// ghost the FLT viz draws beside the solid curve. Each `Some` holds
/// (set, moved) and is `None` while the two share a pixel, so a still
/// modulation redraws nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModMark {
    /// Columns of the cutoff corner.
    pub cutoff: Option<(i32, i32)>,
    /// Rows of the resonance peak's top.
    pub res: Option<(i32, i32)>,
}

/// Gap below the plot's base to the cutoff band, and the band's height.
const MARK_DY: i32 = 4;
const MARK_H: i32 = 3;
/// The resonance band's column, right of the plot.
const MARK_RES_X: i32 = theme::VIZ_RIGHT + 5;

impl ModMark {
    /// The mark for the set `cutoff`/`reso` and where modulation puts them
    /// (all 0..1).
    pub fn of(cutoff: f32, moved_cutoff: f32, reso: f32, moved_reso: f32) -> Self {
        let w = (theme::VIZ_RIGHT - theme::VIZ_LEFT) as f32;
        let x = |c: f32| theme::VIZ_LEFT + (w * clampf(c, 0.0, 1.0)) as i32;
        let y = |r: f32| {
            FILTER_PASS_Y - ((FILTER_PASS_Y - PLOT_TOP) as f32 * clampf(r, 0.0, 1.0)) as i32
        };
        let apart = |a: i32, b: i32| (a != b).then_some((a, b));
        Self {
            cutoff: apart(x(cutoff), x(moved_cutoff)),
            res: apart(y(reso), y(moved_reso)),
        }
    }

    /// A fingerprint: equal while the mark draws the same pixels.
    pub fn key(&self) -> u32 {
        // Columns span the 216 px plot (x 12..=228) and rows 40..=72: each
        // fits a byte.
        const _: () = assert!(theme::VIZ_RIGHT < 256 && FILTER_PASS_Y < 256);
        let p =
            |s: Option<(i32, i32)>| s.map_or(0, |(a, b)| (a as u32 & 0xff) << 8 | b as u32 & 0xff);
        p(self.cutoff) | p(self.res) << 16
    }

    /// The boxes the mark can occupy (x, y, w, h): the cutoff band under
    /// the plot, the resonance band right of it. Neither touches the curve.
    pub const BOXES: [(i32, i32, i32, i32); 2] = [
        (
            theme::VIZ_LEFT - 2,
            PLOT_BASE + MARK_DY - 1,
            theme::VIZ_RIGHT - theme::VIZ_LEFT + 5,
            MARK_H + 2,
        ),
        (
            MARK_RES_X - 3,
            PLOT_TOP - 1,
            7,
            FILTER_PASS_Y - PLOT_TOP + 3,
        ),
    ];

    /// Faint band from the set value to the moved one, and a ghost tick
    /// where modulation has it now. Secondary: grey, never the accent.
    pub fn draw<D>(&self, d: &mut D)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let y0 = PLOT_BASE + MARK_DY;
        if let Some((a, b)) = self.cutoff {
            draw::fill_rect(d, a.min(b), y0, (a - b).abs() + 1, MARK_H, theme::FAINT);
            draw::fill_rect(d, b, y0 - 1, 1, MARK_H + 2, theme::MID);
        }
        if let Some((a, b)) = self.res {
            draw::fill_rect(d, MARK_RES_X, a.min(b), 3, (a - b).abs() + 1, theme::FAINT);
            draw::fill_rect(d, MARK_RES_X - 2, b, 7, 1, theme::MID);
        }
    }
}
