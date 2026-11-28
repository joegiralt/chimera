// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

use super::OrbitFrame;
use super::custom_page::{chord_name, numeral};
use super::scn_page::loop_x;
use crate::orbit::chords::harmony;
use crate::ui::draw;
use crate::ui::fmt::FmtBuf;
use crate::ui::theme::{self, VIZ_LEFT, VIZ_RIGHT};
use u8g2_fonts::FontRenderer;

/// The chips' top and height, and the gap between them.
const CHIP_TOP: i32 = 124;
const CHIP_H: i32 = 38;
const CHIP_GAP: i32 = 4;
/// A played chord's name's baseline, over its dot.
const PLAYED_Y: i32 = CHIP_TOP + 22;
/// A played chord's name, largest first.
static CHIP_FONTS: [&FontRenderer; 3] = [
    &theme::FONT_VALUE,
    &theme::FONT_LABEL_BOLD,
    &theme::FONT_LABEL,
];
/// The loop's line under the chips.
const LOOP_Y: i32 = CHIP_TOP + CHIP_H + 8;

/// CHRD: a chip per segment, its degree over its chord, the one playing
/// lit, the one DEGREE edits outlined, a played chord dotted; under them
/// the loop's bars and where the clock is in them.
pub fn chords<D>(d: &mut D, f: &OrbitFrame)
where
    D: DrawTarget<Color = Rgb565>,
{
    let c = f.chords();
    let st = &f.ui.status;
    let n = c.segs.get() as i32;
    let cw = (VIZ_RIGHT - VIZ_LEFT - CHIP_GAP * (n - 1)) / n;
    let playing = st.running.then_some(st.seg as usize);
    for i in 0..n as usize {
        let x = VIZ_LEFT + i as i32 * (cw + CHIP_GAP);
        let lit = playing == Some(i);
        let (fill, ink, sub) = if lit {
            (theme::ACCENT, theme::BG, theme::BG)
        } else {
            (theme::ACCENT_SOFT, theme::INK, theme::MID)
        };
        draw::round_rect(d, x, CHIP_TOP, cw, CHIP_H, 5, fill);
        if i == f.ui.seg_of(c) {
            draw::round_outline(d, x, CHIP_TOP, cw, CHIP_H, 5, theme::INK2);
        }
        let mid = x + cw / 2;
        let name = chord_name(c, i);
        if c.played[i].is_some() {
            // A played chord has no degree: its name is the main line, in
            // the largest font it fits, else its root's; its dot under it,
            // centred, clear of any text however narrow the chip.
            let root = FmtBuf::of(format_args!("{}", harmony(c, i).chord.root()));
            let fit = [name.as_str(), root.as_str()]
                .into_iter()
                .find_map(|t| Some((t, draw::fit_font(&CHIP_FONTS, t, cw - 4)?)));
            if let Some((t, font)) = fit {
                draw::text_center(d, font, t, mid, PLAYED_Y, ink, 0);
            }
            draw::dot(d, mid, CHIP_TOP + CHIP_H - 7, 2, theme::INK2);
            continue;
        }
        let top = numeral(c, i);
        let font = draw::fit_font(&[&theme::FONT_VALUE], top.as_str(), cw - 4)
            .unwrap_or(&theme::FONT_LABEL_BOLD);
        draw::text_center(d, font, top.as_str(), mid, CHIP_TOP + 18, ink, 0);
        if draw::text_width(&theme::FONT_LABEL, name.as_str(), 0) <= cw - 4 {
            draw::text_center(
                d,
                &theme::FONT_LABEL,
                name.as_str(),
                mid,
                CHIP_TOP + 32,
                sub,
                0,
            );
        }
    }
    let bars = c.bars.get() as i32;
    draw::fill_rect(d, VIZ_LEFT, LOOP_Y, VIZ_RIGHT - VIZ_LEFT, 1, theme::FAINT);
    for b in 0..=bars {
        let x = VIZ_LEFT + (VIZ_RIGHT - VIZ_LEFT) * b / bars;
        draw::fill_rect(d, x, LOOP_Y - 2, 1, 5, theme::MID);
    }
    if let Some(x) = loop_x(f) {
        draw::dot(d, x, LOOP_Y, 3, theme::ACCENT);
    }
}
