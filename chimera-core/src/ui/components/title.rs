// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::upper;
use crate::dsp::filter::FilterKind;
use crate::dsp::modal::{EXCITER_NAMES, ModalPage};
use crate::part::DacPair;
use crate::project::{PartId, PartSet};
use crate::ui::block_def::{BlockDef, SlotBinding};
use crate::ui::block_registry::FILTER_MOD;
use crate::ui::draw;
use crate::ui::fmt::FmtBuf;
use crate::ui::theme;
use core::fmt::Write;
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

/// Whether `def`'s cells are the exciter's (EXC): its name is the exciter's.
fn is_exciter(def: &BlockDef) -> bool {
    def.params
        .iter()
        .any(|s| matches!(s.binding, SlotBinding::ModalPanel(ModalPage::Exciter, _)))
}

/// Whose page a header names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Head {
    Sound(PartId),
    /// A Part's mixer, or the FX entered from it.
    Mix(PartId),
    /// SETTINGS: its leaves draw a breadcrumb instead.
    Settings,
    /// ORBIT's RING pages, on the ring they edit.
    Ring(crate::orbit::RingIdx),
    /// ORBIT's other pages, on the scene they play.
    Orbit(crate::orbit::scene::SceneIdx),
}

/// A header's text: context, page name, and the OUT warning.
pub struct HeaderText {
    pub context: FmtBuf,
    pub name: FmtBuf,
    pub warn: Option<&'static str>,
}

/// `PART 2 · SOUND` or `PART 2 · MIX` and the page (`FILTER`, `SENDS`),
/// with `models`' pad (the caller's: a page that edits it)
/// `PART 2 · 02 TONE SNARE` (`02 SNARE` where the short page name leaves
/// it too long),
/// or `SETTINGS`; `suffix` follows the name (`/ B`). A page of the
/// exciter's cells is named after MODAL's exciter (PLUCK, STRIKE, BOW),
/// TAPE's model page after its machine (STRETCH); FLT › MOD on DIRTY or
/// LADDER, which speak CLEAN's cells, names its type (`kind`).
/// `OUT P2`/`OUT P3` warns on a Part's pages when `out` isn't P1 (ADR
/// 0057); `closed` (bank 2's `UPDATE`, ADR 0141) before it. A name too long
/// for the line falls back to the page's short one.
pub fn header_text(
    head: Head,
    def: &BlockDef,
    models: impl Into<crate::ui::view::Models>,
    kind: FilterKind,
    suffix: &str,
    out: DacPair,
    closed: Option<&'static str>,
) -> HeaderText {
    let models = models.into();
    // A pad's page (the caller's `pad`) names the pad and its machine in
    // full where it fits.
    let pad = models.pad;
    let context = |full: bool| {
        let mut context = FmtBuf::new();
        let _ = match (head, pad) {
            (Head::Sound(p), Some((n, m))) => {
                let name = match full {
                    true => crate::ui::kit_band::name(m),
                    false => crate::ui::kit_band::word(m),
                };
                let n = crate::ui::view::PAD_NUMBERS[n.index()];
                write!(context, "PART {} · {n} {name}", p.index() + 1)
            }
            (Head::Sound(p), None) => write!(context, "PART {} · SOUND", p.index() + 1),
            (Head::Mix(p), _) => write!(context, "PART {} · MIX", p.index() + 1),
            (Head::Settings, _) => context.write_str("SETTINGS"),
            (Head::Ring(r), _) => write!(context, "RING {}", r.get() + 1),
            (Head::Orbit(n), _) => write!(context, "SCENE {}", n.get() + 1),
        };
        context
    };
    let warn = match (head, out) {
        (Head::Settings | Head::Ring(_) | Head::Orbit(_), _) => None,
        _ if closed.is_some() => closed,
        (_, DacPair::P1) => None,
        (_, DacPair::P2) => Some("OUT P2"),
        (_, DacPair::P3) => Some("OUT P3"),
    };
    let named = |full: bool| {
        let mut name = match (full, is_exciter(def)) {
            (true, true) => upper(EXCITER_NAMES[models.modal as usize]),
            _ if def.id == crate::ui::block_registry::TAPE_MODEL.id => {
                upper(crate::dsp::tape_engine::MACHINE_NAMES[usize::from(models.tape.index())])
            }
            (true, false) if def.id == FILTER_MOD.id && kind == FilterKind::Dirty => {
                upper("Dirty Mod")
            }
            (true, false) if def.id == FILTER_MOD.id && kind == FilterKind::Ladder => {
                upper("Ladder Mod")
            }
            (true, false) if def.id == FILTER_MOD.id && kind == FilterKind::Sem => upper("SEM Mod"),
            (true, false) => upper(def.name),
            (false, _) => upper(def.short),
        };
        let _ = name.write_str(suffix);
        name
    };
    let mut h = HeaderText {
        context: context(true),
        name: named(true),
        warn,
    };
    if !header_fits(&h) {
        h.name = named(false);
    }
    if !header_fits(&h) && pad.is_some() {
        h.context = context(false);
    }
    h
}

/// Right edge of the CPU readout and of the OUT warning.
const HEADER_RIGHT: i32 = theme::HEADER_DOT_X - 8;
/// How far the CPU readout moves left for ORBIT's beat dot: one dot.
const ORBIT_DOT_SHIFT: i32 = theme::HEADER_DOT_X - theme::ORBIT_DOT_X;

/// Gap between the context and the name.
const HEADER_GAP: i32 = 7;
/// Least gap before what the header draws on the right.
const RIGHT_GAP: i32 = 6;

/// Where the context and name end.
fn header_end(context: &str, name: &str) -> i32 {
    theme::MARGIN_X
        + draw::text_width(&theme::FONT_LABEL, context, theme::LABEL_TRACKING)
        + HEADER_GAP
        + draw::text_width(&theme::FONT_LABEL_BOLD, name, theme::LABEL_TRACKING)
}

/// Whether the context and name end `RIGHT_GAP` short of the OUT warning,
/// or of ORBIT's beat dot, which may show on any page.
pub fn header_fits(h: &HeaderText) -> bool {
    let right = match h.warn {
        Some(warn) => {
            HEADER_RIGHT - draw::text_width(&theme::FONT_LABEL, warn, theme::LABEL_TRACKING)
        }
        None => theme::ORBIT_DOT_X - theme::HEADER_DOT_R,
    };
    header_end(h.context.as_str(), h.name.as_str()) + RIGHT_GAP <= right
}

/// The Part dots: which Part the page is on, and which have voices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartDots {
    pub current: PartId,
    pub live: PartSet,
}

/// What a header shows of the instrument beside its words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeaderStatus {
    /// A Part's page: its dots.
    pub parts: Option<PartDots>,
    /// The live output is above silence: the sounding dot.
    pub sounding: bool,
    /// Audio load (0 = not measured).
    pub load_pct: u8,
    /// ORBIT's beat dot: its fill while ORBIT runs.
    pub orbit_dot: Option<u8>,
}

/// Header band (y 0..28): grey context label, bold name, the OUT warning
/// or else the audio load when measured, and the dots (`header_dots`).
/// The load moves left by one dot while ORBIT's shows.
pub fn header<D>(d: &mut D, context: &str, name: &str, warn: Option<&str>, s: HeaderStatus)
where
    D: DrawTarget<Color = Rgb565>,
{
    let y = theme::HEADER_BASELINE;
    let x = theme::MARGIN_X
        + draw::text_tracked(
            d,
            &theme::FONT_LABEL,
            context,
            theme::MARGIN_X,
            y,
            theme::MID,
            theme::LABEL_TRACKING,
        );
    draw::text_tracked(
        d,
        &theme::FONT_LABEL_BOLD,
        name,
        x + HEADER_GAP,
        y,
        theme::INK,
        theme::LABEL_TRACKING,
    );
    if let Some(warn) = warn {
        draw::text_right(
            d,
            &theme::FONT_LABEL,
            warn,
            HEADER_RIGHT,
            y,
            theme::WARN,
            theme::LABEL_TRACKING,
        );
    } else if s.load_pct > 0 {
        let mut buf = FmtBuf::new();
        let _ = write!(buf, "CPU {}%", s.load_pct);
        let color = match s.load_pct {
            81.. => theme::ALERT,
            61..=80 => theme::WARN,
            _ => theme::MID,
        };
        // The bench readout yields to a long page name.
        let right = HEADER_RIGHT
            - if s.orbit_dot.is_some() {
                ORBIT_DOT_SHIFT
            } else {
                0
            };
        let w = draw::text_width(&theme::FONT_LABEL, buf.as_str(), 0);
        if header_end(context, name) + RIGHT_GAP <= right - w {
            draw::text_right(d, &theme::FONT_LABEL, buf.as_str(), right, y, color, 0);
        }
    }
    header_dots(d, s);
}

/// The header's dots: the sounding dot, accent while the instrument
/// sounds; left of it while ORBIT runs, its beat dot, an outline filled
/// as far as `s.orbit_dot` (255 full, 0 an outline). Palette colours only,
/// so the fill is a radius, not a shade.
pub fn header_dots<D>(d: &mut D, s: HeaderStatus)
where
    D: DrawTarget<Color = Rgb565>,
{
    if let Some(p) = s.parts {
        part_dots(d, p);
    }
    let (y, r) = (theme::HEADER_DOT_Y, theme::HEADER_DOT_R);
    if s.sounding {
        draw::dot(d, theme::HEADER_DOT_X, y, r, theme::ACCENT);
    }
    if let Some(fill) = s.orbit_dot {
        let x = theme::ORBIT_DOT_X;
        draw::ring(d, x, y, r, theme::ACCENT, 1);
        let filled = (r * fill as i32 + 127) / 255;
        if filled > 0 {
            draw::dot(d, x, y, filled, theme::ACCENT);
        }
    }
}

/// Six dots, one a Part: the current one filled bright green, larger, a sounding
/// one a ring, the rest small and faint.
fn part_dots<D>(d: &mut D, p: PartDots)
where
    D: DrawTarget<Color = Rgb565>,
{
    let (y, r) = (theme::PART_DOT_Y, theme::PART_DOT_R);
    for id in PartId::ALL {
        let x = theme::PART_DOT_X + id.index() as i32 * theme::PART_DOT_PITCH;
        match (id == p.current, p.live.contains(id)) {
            (true, _) => draw::dot(d, x, y, r + 1, theme::PART_LIVE),
            (false, true) => draw::ring(d, x, y, r, theme::ACCENT, 1),
            (false, false) => draw::dot(d, x, y, r - 1, theme::FAINT),
        }
    }
}

/// Overlay title in the header band: grey context, an arrow, bold name
/// (`LOAD SOUND → PART 1`).
pub fn title_to<D>(d: &mut D, context: &str, name: &str)
where
    D: DrawTarget<Color = Rgb565>,
{
    let y = theme::HEADER_BASELINE;
    let x = theme::MARGIN_X
        + draw::text_tracked(
            d,
            &theme::FONT_LABEL,
            context,
            theme::MARGIN_X,
            y,
            theme::MID,
            theme::LABEL_TRACKING,
        )
        + 6;
    let x = x + draw::arrow(d, x, y, theme::MID) + 5;
    draw::text_tracked(
        d,
        &theme::FONT_LABEL_BOLD,
        name,
        x,
        y,
        theme::INK,
        theme::LABEL_TRACKING,
    );
}
