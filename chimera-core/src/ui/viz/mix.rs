// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::clampf;
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

use crate::dsp::voice_fx::look::{self, Rows};
use crate::ui::draw;
use crate::ui::theme;

/// One Part in the Mixer overview.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    /// 0..1
    pub level: f32,
    /// −1 (left) .. 1 (right)
    pub pan: f32,
}

/// Bar x of Part `i` in the overview.
pub fn strip_x(i: usize) -> i32 {
    20 + i as i32 * 36
}
pub const STRIP_NUM_Y: i32 = 128;
pub const STRIP_TOP: i32 = 132;
pub const STRIP_H: i32 = 38;
pub const STRIP_PAN_Y: i32 = 177;

/// Mixer PART viz band: each Part's level bar and pan dot, `selected` lit.
pub fn parts_overview<D>(d: &mut D, strips: &[Strip], selected: usize)
where
    D: DrawTarget<Color = Rgb565>,
{
    let mut num = crate::ui::fmt::FmtBuf::new();
    for (i, s) in strips.iter().enumerate() {
        let (x, sel) = (strip_x(i), i == selected);
        num.clear();
        let _ = core::fmt::Write::write_fmt(&mut num, format_args!("{}", i + 1));
        let (font, color) = if sel {
            (&theme::FONT_LABEL_BOLD, theme::INK)
        } else {
            (&theme::FONT_LABEL, theme::MID)
        };
        draw::text_center(d, font, num.as_str(), x + 4, STRIP_NUM_Y, color, 0);
        draw::fill_rect(d, x, STRIP_TOP, 8, STRIP_H, theme::FAINT);
        let h = (STRIP_H as f32 * clampf(s.level, 0.0, 1.0) + 0.5) as i32;
        let fill = if sel {
            theme::ACCENT
        } else if s.level > 0.0 {
            theme::BAR_REST
        } else {
            theme::FAINT
        };
        draw::fill_rect(d, x, STRIP_TOP + STRIP_H - h, 8, h, fill);
        draw::fill_rect(d, x - 6, STRIP_PAN_Y, 20, 1, theme::FAINT);
        let px = x + 4 + libm::roundf(clampf(s.pan, -1.0, 1.0) * 10.0) as i32;
        draw::dot(
            d,
            px,
            STRIP_PAN_Y,
            2,
            if sel { theme::INK } else { theme::MID },
        );
    }
}

/// The FX flow's node labels, in the Mixer chain's order.
pub const FX_NODES: [&str; 5] = ["IN", "CHR", "DLY", "REV", "OUT"];
pub const FLOW_Y: i32 = 146;
pub const FLOW_SEND_Y: i32 = 176;

/// FX pages and SENDS: IN → CHR → DLY → REV → OUT on a line (the
/// pre-refresh flow diagram, drawn with the map's nodes). `lit` (0 = CHR)
/// is the page's effect, or on SENDS the focused send: an INK pill, so the
/// map's pill stays the page's one accent pill. `sends` shows each send
/// level under its effect.
pub fn effects_flow<D>(d: &mut D, lit: Option<usize>, sends: Option<[f32; 3]>)
where
    D: DrawTarget<Color = Rgb565>,
{
    use crate::ui::dungeon_map::{node_x, pill_node, ring_node};
    let n = FX_NODES.len();
    draw::fill_rect(
        d,
        theme::MAP_X0,
        FLOW_Y,
        theme::MAP_X1 - theme::MAP_X0,
        1,
        theme::FAINT,
    );
    for (i, label) in FX_NODES.iter().enumerate() {
        let x = node_x(i, n);
        let fx = i.checked_sub(1).filter(|&k| k < 3);
        if fx.is_some() && fx == lit {
            pill_node(d, x, FLOW_Y, label, theme::INK);
        } else {
            ring_node(d, x, FLOW_Y, label, FLOW_Y + 18);
        }
        if let (Some(k), Some(levels)) = (fx, sends) {
            let fill = if lit == Some(k) {
                theme::ACCENT
            } else {
                theme::BAR_REST
            };
            draw::bar(
                d,
                x - 14,
                FLOW_SEND_Y,
                28,
                2,
                levels[k],
                false,
                theme::FAINT,
                fill,
            );
        }
    }
}

/// FLT › FX's strip: `source › FX › FLT`, or `source › FLT › FX` for
/// POST, the FX node lit. The same nodes as `effects_flow`.
pub fn fx_strip<D>(d: &mut D, source: &str, post: bool, y: i32)
where
    D: DrawTarget<Color = Rgb565>,
{
    use crate::ui::dungeon_map::{node_x, pill_node, ring_node};
    draw::fill_rect(
        d,
        theme::MAP_X0,
        y,
        theme::MAP_X1 - theme::MAP_X0,
        1,
        theme::FAINT,
    );
    let order = if post {
        [source, "FLT", "FX"]
    } else {
        [source, "FX", "FLT"]
    };
    for (i, label) in order.into_iter().enumerate() {
        let x = node_x(i, 3);
        if label == "FX" {
            pill_node(d, x, y, label, theme::INK);
        } else {
            ring_node(d, x, y, label, y + 18);
        }
    }
}

const _: () = assert!(look::COLS == (theme::VIZ_RIGHT - theme::VIZ_LEFT + 1) as usize);

/// The FX type's transfer, `rows` from the door (`look::trace`): the sine
/// period in FAINT, the type's curve of it in INK, about row `cy`.
pub fn fx_curve<D>(d: &mut D, cy: i32, rows: &Rows)
where
    D: DrawTarget<Color = Rgb565>,
{
    for (r, color) in rows.iter().zip([theme::FAINT, theme::INK]) {
        for (i, w) in r.windows(2).enumerate() {
            let x = theme::VIZ_LEFT + i as i32;
            draw::line(d, x, cy - w[0] as i32, x + 1, cy - w[1] as i32, color, 1);
        }
    }
}
