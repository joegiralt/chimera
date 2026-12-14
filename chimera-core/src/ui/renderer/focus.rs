// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::cells::{MATRIX_AMOUNT_SLOT, amount_of, band_label, held_on, inert, look, value_text};
use super::{Frame, Renderer};
#[cfg(feature = "midi-map")]
use crate::ui::PrimeStatus;
use crate::ui::audio_page;
use crate::ui::block_def::VizType;
use crate::ui::components::{self, Head};
use crate::ui::fmt::FmtBuf;
use crate::ui::glyph::Gauge;
use crate::ui::hint;
use crate::ui::page::PageLayout;
use crate::ui::theme;
use crate::ui::view::{self, View};
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

impl Renderer {
    /// Focus band: the focused slot large (nothing for an empty slot).
    pub(super) fn draw_focus<D>(&self, display: &mut D, f: &Frame)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        if f.def.layout == PageLayout::Matrix {
            return crate::ui::mod_grid::draw_readout(
                display,
                f.matrix,
                amount_of(self.anim[MATRIX_AMOUNT_SLOT].target()),
                inert(f),
                f.hint(view::matrix_hint(f.matrix)),
            );
        }
        if f.def.viz == VizType::AudioStats {
            return audio_page::draw_focus(display, f.def, f.audio, f.text);
        }
        if f.def.viz == VizType::Pool {
            return crate::ui::pool_page::draw_focus(display, f.pool, f.text);
        }
        let view = view::view(f.def, f.focus, &f.ctx);
        if view == View::Empty {
            return;
        }
        if let Some(o) = &f.orbit_focus {
            let (label, text) = (o.label.as_str(), o.text.as_str());
            components::focus_band(
                display,
                label,
                text,
                o.gauge,
                look(f, f.focus),
                f.prime_status,
                f.text,
            );
            let right = hint_right(&o.gauge);
            return hint::focus(display, f.hint(o.hint), f.text, right);
        }
        let v = self.set[f.focus].target();
        let held = held_on(f, &view).map(|h| h.code());
        // The cell's own text where bank 2 can't say (NEEDS UPDATE).
        let word = view
            .addr()
            .filter(|&a| crate::bank2::closed_text(a, v, f.bank2).is_none())
            .and_then(|a| view::readout_word(a, v, held));
        let buf = match word {
            Some(w) => {
                let mut b = FmtBuf::new();
                let _ = core::fmt::Write::write_str(&mut b, w);
                b
            }
            None => value_text(f, f.focus, v),
        };
        let gauge = self.gauge(f);
        let label = band_label(f, &view);
        components::focus_band(
            display,
            label.as_str(),
            buf.as_str(),
            gauge,
            look(f, f.focus),
            f.prime_status,
            f.text,
        );
        // Sensing: learn's hint line, whatever the cell's own (spec § 8.1).
        #[cfg(feature = "midi-map")]
        if let Some(PrimeStatus::Learn(Some(crate::ui::learn::LearnNote::Sensing(s)))) =
            f.prime_status
        {
            if s.sure() {
                hint::draw(
                    display,
                    crate::ui::learn::DONE,
                    theme::MARGIN_X,
                    hint::FOCUS_Y,
                );
            }
            return;
        }
        // Pointing: its keys, whatever the cell's own (ADR 0288).
        // Pointing: its keys, over the cell's own (ADR 0288).
        if f.point().is_some() {
            return hint::focus(display, Self::focus_hint(f), f.text, hint_right(&gauge));
        }
        // A pickup waiting: which way to turn, over the cell's own hint.
        // Never LARGE: it is near the line's whole width at NORMAL.
        if let Some(h) = f.pickup {
            return hint::draw(display, h, theme::MARGIN_X, hint::FOCUS_Y);
        }
        let part = &f.parts[f.active_part.index()];
        let sound = &part.sound;
        let tuning = view
            .addr()
            .and_then(|a| view::part_note(a, f.tuned, f.active_part, part));
        let tonal = view.addr().and_then(|a| {
            view::tonal_note(a, &f.ctx)
                .or_else(|| view::kit_or_voices_note(a, f.pads.kit, f.parts, f.active_part))
                .or_else(|| view::ratio_note(a, sound))
        });
        // SOURCE has no address: its own state says what to do (private #709).
        let (at, src) = match view {
            View::Source(s) => (None, Some(s)),
            v => (v.addr(), v.addr().map(|_| f.ctx.src)),
        };
        let note = src
            .and_then(|s| view::band_note(at, sound, s))
            .or_else(|| at.and_then(|a| view::delay_note(a, &f.ctx)))
            .or(tuning.as_ref().map(|l| l.as_str()))
            .or(tonal.as_ref().map(|l| l.as_str()))
            .or_else(|| view::clash_note(&view, &f.ctx));
        match (f.held.filter(|s| held_on(f, &view) == Some(s.held)), note) {
            (Some(s), _) => {
                let why = crate::ui::held::reason(s.why);
                Self::draw_reason(display, why.as_str(), theme::ALERT)
            }
            (None, Some(n)) => Self::draw_reason(display, n, theme::MID),
            // A card row's load words own the line (chimera#114): SOURCE
            // has no address, so neither a held reason nor a note is drawn
            // over them.
            (None, None) if matches!(view, View::Source(view::SourceState::Card { .. })) => {}
            (None, None) => hint::focus(display, Self::focus_hint(f), f.text, hint_right(&gauge)),
        }
        if let View::Source(view::SourceState::Card { cost, free, .. }) = view {
            crate::ui::source_cell::draw_card_row(display, f.pool, cost, free, f.hints);
        }
    }

    /// The hint the focus band draws now (none with HINTS off). PUSH
    /// ENCODERS on: the pushes' hint over none or the generic LEARN (the
    /// two never fit together); a cell's own words stay.
    pub fn focus_hint(f: &Frame) -> hint::Hint {
        Self::band(f).0
    }

    /// What MST's status line says of KEY's choice while its cell is
    /// touched (ADR 0303): bank 2's (`notes::key`); closed, nothing.
    pub(super) fn key_hint(f: &Frame) -> Option<hint::Hint> {
        let mut out = None;
        crate::bank2::ui_door(|u| u.notes(crate::ui::notes::Ask::Key(f, &mut out)));
        out
    }

    /// The focus band's hint, and whether its cell is a pad's (its words
    /// go on a big viz's status line too). Once per cell: the band and
    /// the status line share it.
    pub(super) fn band(f: &Frame) -> (hint::Hint, bool) {
        if let Some(o) = &f.orbit_focus {
            return (f.hint(o.hint), false);
        }
        let view = view::view(f.def, f.focus, &f.ctx);
        let words = view::closed_words(&view, view::cell_words(f.def, &view, &f.ctx), f.bank2);
        let band = match f.head {
            Head::Mix(_) => crate::ui::feel::Band::Mixer { mix: f.mix },
            Head::Sound(_) => crate::ui::feel::Band::Sound,
            _ => crate::ui::feel::Band::Other,
        };
        let push = if f.push {
            crate::ui::feel::Pushes::On
        } else {
            crate::ui::feel::Pushes::Off
        };
        // With the fine turn in it, bank 2's (ADR 0279); closed, the
        // pushes', the cell's own and the mixer's PART jump.
        let h = crate::bank2::feel::hint(&view, words, band, push).unwrap_or_else(|| {
            let generic = matches!(words, view::Words::Plain | view::Words::Learn);
            if cfg!(feature = "push-encoders") && generic && f.push && view.pushes() {
                crate::ui::push::HINT
            } else if matches!(f.head, Head::Mix(_)) {
                view::mixer_hint(words)
            } else {
                words.hint()
            }
        });
        (f.hint(h), f.hints && matches!(words, view::Words::Pad))
    }

    /// Words in the hint's place: why the cell's choice is dimmed (ALERT),
    /// or a TAPE cell's note (`view::band_note`, MID).
    fn draw_reason<D>(display: &mut D, text: &str, color: Rgb565)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let t = crate::ui::source_cell::tracking(text);
        crate::ui::draw::text_tracked(
            display,
            &theme::FONT_LABEL,
            text,
            theme::MARGIN_X,
            hint::FOCUS_Y,
            color,
            t,
        );
    }
}

/// Where a LARGE focus hint must end: clear of `gauge`, which its taller
/// line would reach (ADR 0154).
pub(super) fn hint_right(gauge: &Gauge) -> i32 {
    components::focus_label_slot(gauge).right
}
