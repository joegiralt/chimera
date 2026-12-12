// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::cells::Look;
use super::gauge::{GAUGE_GAP, Layout, UNIT_GAP, draw_gauge, gauge_left, layout, split_unit};
use crate::ui::PrimeStatus;
use crate::ui::draw;
use crate::ui::glyph::Gauge;
use crate::ui::theme;
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;
use u8g2_fonts::FontRenderer;

/// Focus band (y 28..118): the focused slot's label, its value large, and
/// its `gauge`. A dimmed or absent slot reads as its cell does, with no
/// gauge: a dimmed value in MID, an absent route's dash in INK2. A TAPE
/// cell its machine ignores keeps the machine's glyph beside its dimmed
/// value (ADR 0173), and an LFO cell its mode ignores (CLASSIC PHASE under
/// FREE) its glyph (ADR 0177).
///
/// While a MIX+PLUS `status` is pending (private issue #21) the value readout — the
/// large numerals and the arc gauge — is replaced by the status word(s) at
/// the mid-size value font, so the longest message (`NOT MODULATABLE`)
/// still fits the full row width; the label above is unchanged, so the
/// message still reads against the parameter it was tried on.
///
/// The label takes `size`'s face where it fits left of the gauge (ADR 0154).
pub fn focus_band<D>(
    d: &mut D,
    label: &str,
    value_text: &str,
    gauge: Gauge,
    look: Look,
    status: Option<PrimeStatus>,
    size: theme::TextSize,
) where
    D: DrawTarget<Color = Rgb565>,
{
    focus_label(d, label, &gauge, size);
    let layout = layout(value_text, &gauge);
    // A value too wide for the large numerals (`NEEDS A WAVE TABLE`) reads at
    // the status size, the whole row its own.
    let wide = layout == Layout::Small;
    match status {
        // VA's MODE scope keeps its place: a long MODE name reads in the
        // value font beside it
        None if layout == Layout::SmallBeside => {
            let live = look == Look::Live;
            draw::text_tracked(
                d,
                &theme::FONT_VALUE,
                value_text,
                theme::MARGIN_X,
                theme::FOCUS_VALUE_Y,
                if live { theme::INK } else { theme::MID },
                theme::LABEL_TRACKING,
            );
            if live {
                draw_gauge(d, gauge, size);
            }
        }
        None if wide => {
            draw::text_tracked(
                d,
                &theme::FONT_VALUE,
                value_text,
                theme::MARGIN_X,
                theme::FOCUS_VALUE_Y,
                if look == Look::Live {
                    theme::INK
                } else {
                    theme::MID
                },
                theme::LABEL_TRACKING,
            );
        }
        Some(status) => {
            let text;
            let status = if cfg!(feature = "midi-map") {
                text = status.text(label);
                text.as_str()
            } else {
                status.label()
            };
            draw::text_tracked(
                d,
                status_font(status),
                status,
                theme::MARGIN_X,
                theme::FOCUS_VALUE_Y,
                theme::INK,
                theme::LABEL_TRACKING,
            );
        }
        // A TAPE cell its machine ignores, an LFO cell its mode ignores:
        // dimmed, its glyph as it was.
        None if look == Look::Dimmed && matches!(gauge, Gauge::Tape(_) | Gauge::Lfo(_)) => {
            focus_value(d, value_text, gauge, layout, theme::MID, size)
        }
        None if look != Look::Live => {
            let color = match look {
                Look::Absent => theme::INK2,
                _ => theme::MID,
            };
            big_value(d, value_text, color, color);
        }
        None => focus_value(d, value_text, gauge, layout, theme::INK, size),
    }
}

/// A BigViz page's prime status (private issue #21): one line at the top of the viz
/// band, in the focus band's status style, between the header and
/// `viz::PLOT_TOP` — above every curve and the touched-value readout, which
/// is clamped to the plot. The strip behind the text is cleared first so a
/// curve point at the plot's top edge can't run into the letters.
/// Its width drawn, in px.
pub fn viz_status<D>(d: &mut D, status: PrimeStatus, label: &str) -> i32
where
    D: DrawTarget<Color = Rgb565>,
{
    let text;
    let label = if cfg!(feature = "midi-map") {
        text = status.text(label);
        text.as_str()
    } else {
        status.label()
    };
    let font = status_font(label);
    let w = draw::text_width(font, label, theme::LABEL_TRACKING);
    draw::fill_rect(
        d,
        theme::MARGIN_X - 2,
        theme::HEADER_BOTTOM,
        w + 4,
        crate::ui::viz::PLOT_TOP - theme::HEADER_BOTTOM,
        theme::BG,
    );
    draw::text_tracked(
        d,
        font,
        label,
        theme::MARGIN_X,
        theme::BIGVIZ_STATUS_Y,
        theme::INK,
        theme::LABEL_TRACKING,
    );
    w
}

/// A status's face: the value font, or the bold label's where that runs
/// past the row (learn's `CC 3 ON CH 2, PART ON CH 1`).
pub fn status_font(s: &str) -> &'static FontRenderer {
    // Only learn's words run long.
    if !cfg!(feature = "midi-map")
        || draw::text_width(&theme::FONT_VALUE, s, theme::LABEL_TRACKING) <= theme::CONTENT_W
    {
        &theme::FONT_VALUE
    } else {
        &theme::FONT_LABEL_BOLD
    }
}

/// Focus label at the margin, at `size` where it fits left of `gauge`.
fn focus_label<D>(d: &mut D, label: &str, gauge: &Gauge, size: theme::TextSize)
where
    D: DrawTarget<Color = Rgb565>,
{
    draw::text_fit(
        d,
        theme::Face::Value,
        size,
        label,
        theme::MARGIN_X,
        theme::FOCUS_LABEL_Y,
        theme::MID,
        theme::LABEL_TRACKING,
        focus_label_slot(gauge),
    );
}

/// The focus label's slot: the band's top to clear of the large value,
/// the margin to the gauge (less `GAUGE_GAP`) or the far margin.
pub fn focus_label_slot(gauge: &Gauge) -> draw::Slot {
    let far = theme::SCREEN_W - theme::MARGIN_X;
    draw::Slot {
        left: theme::MARGIN_X,
        top: theme::HEADER_BOTTOM,
        right: gauge_left(gauge).map_or(far, |l| l - GAUGE_GAP),
        bottom: theme::FOCUS_LABEL_Y + 4,
    }
}

/// The least gap between the value and a TAPE glyph, px.
pub const TAPE_GAP: i32 = 8;

/// The least gap between the value and an LFO glyph, px.
pub const GLYPH_GAP: i32 = 8;

/// The value large and its gauge; with none, the text has the band.
fn focus_value<D>(
    d: &mut D,
    value_text: &str,
    gauge: Gauge,
    layout: Layout,
    ink: Rgb565,
    size: theme::TextSize,
) where
    D: DrawTarget<Color = Rgb565>,
{
    if let Gauge::Tape(_) | Gauge::Braid(_) = gauge {
        // Beside a TAPE glyph or the braid a long word (CAPSTAN, FLANGER)
        // drops to the readout size.
        if layout == Layout::NoGauge {
            draw::text(
                d,
                &theme::FONT_READOUT,
                value_text,
                theme::FOCUS_VALUE_X,
                theme::FOCUS_VALUE_Y,
                ink,
            );
        } else {
            big_value(d, value_text, ink, theme::MID);
        }
        draw_gauge(d, gauge, size);
        return;
    }
    if let Gauge::Lfo(g) = gauge {
        // Beside an LFO glyph a long word (RETRIG, CLASSIC) drops to the
        // readout size, as TAPE's do.
        if layout == Layout::NoGauge {
            let (number, unit) = split_unit(value_text);
            let x = theme::FOCUS_VALUE_X
                + draw::text(
                    d,
                    &theme::FONT_READOUT,
                    number,
                    theme::FOCUS_VALUE_X,
                    theme::FOCUS_VALUE_Y,
                    ink,
                );
            if !unit.is_empty() {
                draw::text(
                    d,
                    &theme::FONT_VALUE,
                    unit,
                    x + UNIT_GAP,
                    theme::FOCUS_VALUE_Y,
                    theme::MID,
                );
            }
        } else {
            big_value(d, value_text, ink, theme::MID);
        }
        return crate::ui::lfo_glyph::draw(d, &g);
    }
    big_value(d, value_text, ink, theme::MID);
    if layout == Layout::WithGauge {
        draw_gauge(d, gauge, size);
    }
}

/// `value_text` as a large number with its unit small beside it, on the
/// number's baseline; a word is all large.
fn big_value<D>(d: &mut D, value_text: &str, color: Rgb565, unit_color: Rgb565)
where
    D: DrawTarget<Color = Rgb565>,
{
    let (number, unit) = split_unit(value_text);
    let x = theme::FOCUS_VALUE_X
        + draw::text(
            d,
            &theme::FONT_FOCUS,
            number,
            theme::FOCUS_VALUE_X,
            theme::FOCUS_VALUE_Y,
            color,
        );
    if !unit.is_empty() {
        draw::text(
            d,
            &theme::FONT_VALUE,
            unit,
            x + UNIT_GAP,
            theme::FOCUS_VALUE_Y,
            unit_color,
        );
    }
}
