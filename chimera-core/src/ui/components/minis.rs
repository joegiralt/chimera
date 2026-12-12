// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::clampf;
use crate::ui::draw;
use crate::ui::theme;
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

/// What a cell shows in place of its value text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MiniGlyph {
    /// PLACE: `post` lights the FLT box.
    Place { post: bool },
}

/// An FX box and a FLT box joined by an arrow from `x`, centred on `cy`,
/// in signal order: the effect's box (lit, ACCENT) left for PRE, right for
/// POST. Returns the width.
pub(super) fn place<D>(d: &mut D, x: i32, cy: i32, post: bool) -> i32
where
    D: DrawTarget<Color = Rgb565>,
{
    let (w, h, gap, r) = (14, 10, 12, 2);
    for i in 0..2 {
        let (bx, y) = (x + i * (w + gap), cy - h / 2);
        if (i == 1) == post {
            draw::round_rect(d, bx, y, w, h, r, theme::ACCENT);
        } else {
            draw::round_outline(d, bx, y, w, h, r, theme::MID);
        }
    }
    draw::arrow(d, x + w + (gap - 8) / 2, cy + 3, theme::MID);
    2 * w + gap
}

/// The SWITCH glyph at the band's right: a faint pill track, lit in the
/// accent up to the knob, which slides with `on` (0..1) and reads INK on,
/// MID off.
pub(super) fn switch<D>(d: &mut D, on: f32)
where
    D: DrawTarget<Color = Rgb565>,
{
    let (w, h) = (theme::SWITCH_W, theme::SWITCH_H);
    let (x, y) = (theme::SWITCH_CX - w / 2, theme::ARC_CY - h / 2);
    let on = clampf(on, 0.0, 1.0);
    let knob = x + h / 2 + libm::roundf(on * (w - h) as f32) as i32;
    draw::pill(d, x, y, w, h, theme::FAINT);
    if on > 0.0 {
        draw::pill(d, x, y, knob + h / 2 - x, h, theme::ACCENT);
    }
    let color = if on >= 0.5 { theme::INK } else { theme::MID };
    draw::dot(d, knob, theme::ARC_CY, h / 2 - 4, color);
}

/// The LEVEL BAR glyph near the band's right: a faint track filled in the
/// accent from the bottom to an accent handle at `value` (0..1), and
/// `ticks` dots beside it, MID up to the level, FAINT above, each where
/// the handle's centre sits at that step. Shorter at NORMAL, where the
/// focus hint runs under it.
pub(super) fn level_bar<D>(d: &mut D, value: f32, ticks: u8, size: theme::TextSize)
where
    D: DrawTarget<Color = Rgb565>,
{
    let (x, w) = (theme::LEVEL_X, theme::LEVEL_W);
    let bottom = match size {
        theme::TextSize::Normal => theme::LEVEL_BOTTOM_NORMAL,
        theme::TextSize::Large => theme::LEVEL_BOTTOM,
    };
    let top = theme::ARC_CY - (bottom - theme::ARC_CY);
    let travel = bottom - top - w;
    let v = clampf(value, 0.0, 1.0);
    let rise = libm::roundf(v * travel as f32) as i32;
    draw::pill(d, x - w / 2, top, w, bottom - top, theme::FAINT);
    draw::pill(d, x - w / 2, bottom - w - rise, w, w + rise, theme::ACCENT);
    draw::dot(d, x, bottom - w / 2 - rise, w, theme::ACCENT);
    let n = ticks.max(2) as i32;
    for i in 0..n {
        let y = bottom - w / 2 - i * travel / (n - 1);
        let lit = i as f32 / (n - 1) as f32 <= v + 0.001;
        let color = if lit { theme::MID } else { theme::FAINT };
        draw::dot(d, theme::LEVEL_TICK_X, y, 1, color);
    }
}

/// The CROSSFADER glyph at the band's right: a faint horizontal track `w`
/// px long, a MID centre detent, and an accent cap with a groove at
/// `value` (0 left, 1 right).
pub(super) fn crossfader<D>(d: &mut D, value: f32, w: i32)
where
    D: DrawTarget<Color = Rgb565>,
{
    let cy = theme::ARC_CY;
    let (cap_w, cap_h, track_h) = (theme::XF_CAP_W, theme::XF_CAP_H, theme::XF_TRACK_H);
    let x0 = theme::SCREEN_W - theme::MARGIN_X - w;
    draw::pill(d, x0, cy - track_h / 2, w, track_h, theme::FAINT);
    draw::fill_rect(d, x0 + w / 2 - 1, cy - 7, 2, 14, theme::MID);
    let travel = (w - cap_w) as f32;
    let cx = x0 + cap_w / 2 + libm::roundf(clampf(value, 0.0, 1.0) * travel) as i32;
    draw::round_rect(
        d,
        cx - cap_w / 2,
        cy - cap_h / 2,
        cap_w,
        cap_h,
        3,
        theme::ACCENT,
    );
    draw::fill_rect(d, cx - cap_w / 2 + 2, cy - 1, cap_w - 4, 2, theme::BG);
}

/// STABILITY's spirit level (private #593): a FAINT vial, the wander's reach a
/// FAINT ghost of the bubble's path, two MID marks at the middle and the
/// bubble in the accent `offset` px right of them.
pub(super) fn spirit_level<D>(d: &mut D, offset: i32, reach: i32)
where
    D: DrawTarget<Color = Rgb565>,
{
    let (w, h) = (theme::VIAL_W, theme::VIAL_H);
    let (bw, bh) = (theme::BUBBLE_W, theme::BUBBLE_H);
    let x0 = theme::SCREEN_W - theme::MARGIN_X - w;
    let (cx, cy) = (x0 + w / 2, theme::ARC_CY);
    draw::round_outline(d, x0, cy - h / 2, w, h, (h / 2) as u32, theme::FAINT);
    if reach > 0 {
        draw::pill(
            d,
            cx - reach - bw / 2,
            cy - 2,
            2 * reach + bw,
            4,
            theme::FAINT,
        );
    }
    // The marks just clear of the bubble at rest, through the vial's top.
    for x in [cx - bw / 2 - 3, cx + bw / 2 + 2] {
        draw::fill_rect(d, x, cy - h / 2 - 4, 1, 7, theme::MID);
    }
    draw::pill(d, cx + offset - bw / 2, cy - bh / 2, bw, bh, theme::ACCENT);
}

/// FEEDBACK's glyph (ADR 0190): a low-pass curve with a loop from its
/// output back under the cutoff corner. The loop thickens and the corner
/// wobbles with `|q|` (steps of an eighth): positive a sharp bright
/// zig-zag, negative a soft rounded dip. At 0 the curve is plain and the
/// loop a faint dotted line.
pub(super) fn feedback_loop<D>(d: &mut D, q: i32)
where
    D: DrawTarget<Color = Rgb565>,
{
    let (x0, y0, w, h) = (theme::WAVE_X, theme::WAVE_Y, theme::WAVE_W, theme::WAVE_H);
    draw::round_outline(d, x0, y0, w, h, 4, theme::FAINT);
    let m = q.abs();
    let (cx, cy) = (x0 + 30, y0 + 14);
    let (ex, ey) = (x0 + 58, cy + 18);
    let (by, tip) = (y0 + 41, cy + 8);
    // The loop: output down, back along the bottom, up to the corner.
    let legs = [(ex, ey, ex, by), (ex, by, cx, by), (cx, by, cx, tip)];
    if m == 0 {
        for (ax, ay, bx, bye) in legs {
            let n = (bx - ax).abs().max((bye - ay).abs());
            for i in (0..=n).step_by(3) {
                let (px, py) = (ax + (bx - ax).signum() * i, ay + (bye - ay).signum() * i);
                draw::fill_rect(d, px, py, 1, 1, theme::MID);
            }
        }
    } else {
        let t = 1 + m as u32 / 3;
        for (ax, ay, bx, bye) in legs {
            draw::line(d, ax, ay, bx, bye, theme::MID, t);
        }
    }
    let head = if m == 0 { theme::MID } else { theme::ACCENT };
    draw::line(d, cx, tip, cx - 3, tip + 4, head, 1);
    draw::line(d, cx, tip, cx + 3, tip + 4, head, 1);
    // The curve: flat, the corner, then the roll-off.
    let a = m * 5 / crate::ui::glyph::FEEDBACK_STEPS;
    draw::line(d, x0 + 6, cy, cx - 9, cy, theme::ACCENT, 2);
    if q > 0 {
        let pts = [
            (-9, 0),
            (-6, -a),
            (-3, a / 2),
            (0, -a),
            (3, a / 2),
            (6, -a),
            (9, 0),
        ];
        for i in 1..pts.len() {
            let (p, n) = (pts[i - 1], pts[i]);
            draw::line(d, cx + p.0, cy + p.1, cx + n.0, cy + n.1, theme::INK, 2);
        }
    } else {
        let dip = |dx: i32| cy + a * (81 - dx * dx) / 81;
        for dx in (-9..9).step_by(3) {
            draw::line(
                d,
                cx + dx,
                dip(dx),
                cx + dx + 3,
                dip(dx + 3),
                theme::ACCENT,
                2,
            );
        }
    }
    draw::line(d, cx + 9, cy, cx + 19, cy + 8, theme::ACCENT, 2);
    draw::line(d, cx + 19, cy + 8, ex, ey, theme::ACCENT, 2);
}

/// The scope's points: one a pixel across its frame, less the padding.
pub const SCOPE_N: usize = (theme::WAVE_W - 2 * theme::WAVE_PAD) as usize + 1;
/// The MODE scope's points.
pub const VA_MIX_N: usize = (theme::VA_MIX_W - 2 * theme::WAVE_PAD) as usize + 1;
/// A trace's peak, px from the centre line.
pub const SCOPE_HALF: i32 = theme::WAVE_H / 2 - theme::WAVE_PAD;

/// The scope at the band's right (WAVE's table, a VA oscillator, MODE): a
/// FAINT frame round `trace` (px up from the centre, one a pixel), a
/// dotted FAINT centre line and the trace in the accent.
pub(super) fn scope<D, const N: usize>(d: &mut D, trace: &[i32; N])
where
    D: DrawTarget<Color = Rgb565>,
{
    let w = N as i32 - 1 + 2 * theme::WAVE_PAD;
    let (x0, y0, h) = (
        theme::SCREEN_W - theme::MARGIN_X - w,
        theme::WAVE_Y,
        theme::WAVE_H,
    );
    let cy = y0 + h / 2;
    draw::round_outline(d, x0, y0, w, h, 4, theme::FAINT);
    for x in (x0 + 3..x0 + w - 3).step_by(2) {
        draw::fill_rect(d, x, cy, 1, 1, theme::FAINT);
    }
    let px = |i: usize| x0 + theme::WAVE_PAD + i as i32;
    for i in 1..N {
        draw::line(
            d,
            px(i - 1),
            cy - trace[i - 1],
            px(i),
            cy - trace[i],
            theme::ACCENT,
            2,
        );
    }
}

/// BLEND's end words under its track's ends, MID: the left one from the
/// track's left, the right one to its right.
pub(super) fn blend_ends<D>(d: &mut D, [left, right]: [&str; 2])
where
    D: DrawTarget<Color = Rgb565>,
{
    let end = theme::SCREEN_W - theme::MARGIN_X;
    let rw = draw::text_width(&theme::FONT_LABEL, right, theme::LABEL_TRACKING);
    for (word, x) in [(left, end - theme::BLEND_W), (right, end - rw)] {
        draw::text_tracked(
            d,
            &theme::FONT_LABEL,
            word,
            x,
            theme::XF_ENDS_Y,
            theme::MID,
            theme::LABEL_TRACKING,
        );
    }
}
