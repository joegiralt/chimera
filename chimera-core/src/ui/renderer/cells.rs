// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Frame, Parts, Renderer};
use crate::addr::{BlockRef, ParamAddr};
use crate::dsp::algo::params::AlgoParams;
use crate::dsp::clampf;
use crate::part::DacPair;
#[cfg(feature = "midi-map")]
use crate::ui::PrimeStatus;
use crate::ui::audio_page;
use crate::ui::block_def::{BlockDef, SlotBinding, VizType, slot_addr};
use crate::ui::cell_text::{self};
use crate::ui::components::{self, Head};
use crate::ui::draw;
use crate::ui::fmt::FmtBuf;
use crate::ui::orbit::door as orbit;
use crate::ui::region::{self};
use crate::ui::theme;
use crate::ui::view::{self, EnvKind, SlotCtx, View};
use crate::ui::viz;
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

impl Renderer {
    /// The six cells, first row's labels at `top`.
    pub(super) fn draw_cells<D>(&self, display: &mut D, f: &Frame, top: i32)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        match f.def.viz {
            VizType::AudioStats => {
                return audio_page::draw_cells(display, f.def, f.audio, top, f.text);
            }
            VizType::Pool => {
                return crate::ui::pool_page::draw_cells(display, f.def, f.pool, top, f.text);
            }
            VizType::About => {
                return crate::ui::about_page::draw_cells(
                    display, f.def, f.audio, f.card, top, f.text,
                );
            }
            _ => {}
        }
        for (i, set) in self.set.iter().enumerate() {
            let v = view::view(f.def, i, &f.ctx);
            if v == View::Empty {
                components::cell(display, i, top, None, f.text);
                continue;
            }
            let value = set.current();
            let mut buf = FmtBuf::new();
            match v {
                // The cell keeps a readout's first words: `POLY`, not
                // `POLY (UNPITCHED)`; the focus band reads it whole.
                View::Text { text, .. } => {
                    let end = text.bytes().position(|b| b == b'(').unwrap_or(text.len());
                    let text = text[..end].trim_end();
                    let _ = core::fmt::Write::write_str(&mut buf, text);
                }
                View::Orbit(cell) => buf = orbit::cell_text(cell, &f.orbit, f.ctx.ring),
                View::Source(s) => s.cell(&mut buf),
                // A column wide: NEEDS UPDATE's last word (the band reads it whole).
                _ if v
                    .addr()
                    .and_then(|a| crate::bank2::closed_text(a, set.target(), f.bank2))
                    .is_some() =>
                {
                    let _ = core::fmt::Write::write_str(&mut buf, crate::bank2::NEEDS_UPDATE_CELL);
                }
                _ => buf = param_text(f, i, &v, set.target()),
            }
            // A name wider than the column keeps its first word: `SOFT`,
            // not `SOFT SYNC` (the focus band reads it whole); a pad's
            // MACHINE as `pad_machine_cell` says.
            let one = match v.addr() {
                Some(a) if a == PAD_MACHINE => f.ctx.pad.map(pad_machine_cell),
                _ => buf.as_str().split(' ').next(),
            }
            .unwrap_or("");
            if one.len() < buf.as_str().len()
                && draw::text_width(&theme::FONT_VALUE, buf.as_str(), 0) > CELL_VALUE_W
            {
                let mut first = FmtBuf::new();
                let _ = core::fmt::Write::write_str(&mut first, one);
                buf = first;
            }
            let c = components::Cell {
                label: cell_label(&v),
                text: buf.as_str(),
                value,
                fmt: v.fmt(),
                active: i == f.focus,
                mod_amount: mod_info(f, i),
                look: look(f, i),
                motion: v.addr().and_then(|a| a.spec()).map(|s| s.motion()),
                mini: (v.addr() == Some(PLACE)).then(|| components::MiniGlyph::Place {
                    post: set.current() >= 0.5,
                }),
            };
            let w = components::cell(display, i, top, Some(&c), f.text);
            if let View::Prism { .. } = v {
                let on = &mut crate::ui::tape_strip::On(display);
                let foot = crate::ui::prism::Draw::Foot { slot: i, top };
                crate::bank2::prism::draw(Some(on), f, &self.anim, foot);
            }
            if f.clip > 0.0 && v.addr() == Some(LEVEL) {
                draw::clip_led(
                    display,
                    theme::MARGIN_X + (i % 3) as i32 * theme::CELL_COL_W + w + LED_DX,
                    top + (i / 3) as i32 * theme::CELL_ROW_H + theme::cell_lines(f.text).value
                        - LED_RISE,
                    f.clip,
                );
            }
        }
    }

    /// Header band: context, page name, audio load, sounding dot.
    pub(super) fn draw_header<D>(&self, display: &mut D, f: &Frame)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let h = page_header(f.head, f.def, f.focus, &f.ctx, f.parts, f.bank2);
        components::header(
            display,
            h.context.as_str(),
            h.name.as_str(),
            h.warn,
            f.header_status(),
        );
    }

    // ── Dirty region helpers ─────────────────────────────────────────

    /// Clear a box by direct framebuffer fill.
    pub fn clear_rect_fb(fb: &mut [u16], x: i32, y: i32, w: i32, h: i32) {
        use embedded_graphics::pixelcolor::raw::{RawData, RawU16};
        let bg = RawU16::from(theme::BG).into_inner();
        let sw = theme::SCREEN_W as usize;
        for row in y.max(0) as usize..(y + h).min(theme::SCREEN_H) as usize {
            fb[row * sw + x.max(0) as usize..row * sw + (x + w).min(theme::SCREEN_W) as usize]
                .fill(bg);
        }
    }

    /// Clear a screen region by direct framebuffer fill. Much faster than draw_iter.
    pub fn clear_region_fb(fb: &mut [u16], y_start: u16, y_end: u16) {
        use embedded_graphics::pixelcolor::raw::{RawData, RawU16};
        let bg = RawU16::from(theme::BG).into_inner();
        let start = y_start as usize * theme::SCREEN_W as usize;
        let end = y_end as usize * theme::SCREEN_W as usize;
        fb[start..end].fill(bg);
    }
}

/// The header a page draws: the one place its name is decided, for the
/// screen and for the console's `status`.
pub fn page_header(
    head: Head,
    def: &BlockDef,
    focus: usize,
    ctx: &SlotCtx,
    parts: &Parts,
    bank2: Option<crate::bank2::Bank2Status>,
) -> components::HeaderText {
    let suffix = ["", " / A", " / B"][title_type(def, &ctx.envs) as usize % 3];
    let closed = match head {
        Head::Sound(p) | Head::Mix(p) => {
            crate::bank2::closed_part(parts[p.index()].sound.engine(), bank2)
        }
        Head::Ring(_) | Head::Orbit(_) => crate::bank2::closed_orbit(bank2),
        Head::Settings => None,
    };
    components::header_text(
        head,
        def,
        // The pad's name only where the page edits it.
        view::Models {
            pad: ctx
                .models()
                .pad
                .filter(|_| view::edits_pad(def, focus, ctx)),
            ..ctx.models()
        },
        ctx.kind,
        suffix,
        out_of(head, parts),
        closed,
    )
}

/// The OUT of the Part whose pages these are; P1 in SETTINGS.
pub fn header_out(f: &Frame) -> DacPair {
    out_of(f.head, f.parts)
}

fn out_of(head: Head, parts: &Parts) -> DacPair {
    match head {
        Head::Sound(p) | Head::Mix(p) => parts[p.index()].mix.output,
        Head::Settings | Head::Ring(_) | Head::Orbit(_) => DacPair::P1,
    }
}

/// The ENV page title's TYPE suffix: 0 none, 1 A, 2 B.
pub fn title_type(def: &BlockDef, envs: &[EnvKind; 3]) -> u8 {
    match def.params.first().map(|p| p.binding) {
        Some(SlotBinding::EnvPanel(s, _)) => match envs[s.index()] {
            EnvKind::A(_) => 1,
            EnvKind::B(_) => 2,
        },
        _ => 0,
    }
}

/// How cell `i` of the page reads now: the one place a cell's look is
/// decided, for drawing and for the dirty-region key. Both looks read the
/// Sound's `mod_state`, which every matrix edit syncs, not the UI's mirror.
pub fn look(f: &Frame, i: usize) -> components::Look {
    let sound = &f.parts[f.active_part.index()].sound;
    match view::view(f.def, i, &f.ctx) {
        View::Route { route, .. } => match cell_text::route_absent(sound, route) {
            false => components::Look::Live,
            true => components::Look::Absent,
        },
        View::Source(view::SourceState::Card { .. }) => components::Look::Dimmed,
        v if held_on(f, &v).is_some() => components::Look::Dimmed,
        v if view::is_dimmed(&v, sound, &f.ctx) || view::clash_note(&v, &f.ctx).is_some() => {
            components::Look::Dimmed
        }
        _ => components::Look::Live,
    }
}

/// The focus band's label: FREQ MOD and RES MOD name the source their jack
/// acts as now (`FREQ MOD LFO1`), as the JACK page does.
pub fn band_label(f: &Frame, view: &View) -> FmtBuf {
    use core::fmt::Write;
    let mut label = FmtBuf::new();
    // Sensing, the control heard: `CC 21 → CUTOFF` (spec § 8.1).
    #[cfg(feature = "midi-map")]
    if let Some(PrimeStatus::Learn(Some(crate::ui::learn::LearnNote::Sensing(s)))) = f.prime_status
    {
        crate::ui::learn::label_line(s, view.label(), &mut label);
        return label;
    }
    // An operator's cell: its name in full, bank 2's (ADR 0298).
    if let Some(crate::addr::ParamAddr {
        block: BlockRef::AlgoOp(_),
        param,
    }) = view.addr()
    {
        let page = match f.def.viz.op_page() {
            Some(_) => crate::ui::notes::OpCells::Operator,
            None => crate::ui::notes::OpCells::Group,
        };
        crate::bank2::notes(crate::ui::notes::Ask::OpLabel {
            param,
            page,
            label: &mut label,
        });
        if !label.as_str().is_empty() {
            return label;
        }
    }
    // A tone page's own cell: its words, bank 2's.
    if let View::Prism { cell, .. } = *view
        && let Some(part) = f.parts.get(f.active_part.index())
        && let Some(words) = crate::bank2::prism::words(cell, &f.ctx, &part.sound.params)
    {
        return words.label;
    }
    let _ = label.write_str(view.label());
    if let View::Route {
        route: crate::ui::filter_panel::RouteView::Jack(j),
        ..
    } = view
    {
        let sound = &f.parts[f.active_part.index()].sound;
        let _ = write!(label, " {}", j.effective(sound).tag());
    }
    label
}

/// The matrix's inert columns on the edited Part (`mod_grid::inert_dests`).
pub fn inert(f: &Frame) -> u32 {
    crate::ui::mod_grid::inert_dests(f.matrix, &f.parts[f.active_part.index()].sound)
}

/// Mod-bar amount for cell `i`, if its param is a destination.
pub(crate) fn mod_info(f: &Frame, i: usize) -> Option<f32> {
    slot_addr(f.def, i, &f.ctx).and_then(|a| f.matrix.mod_info_for(a))
}

/// Slot `i`'s value as a cell, the focus band and a viz readout show it
/// (`cell_text::value_text`).
#[inline(never)]
pub(crate) fn value_text(f: &Frame, i: usize, v: f32) -> FmtBuf {
    cell_text::value_text(&f.cell(), i, v)
}

/// The ALGO page's picked cell (ALG A or B is the focus) and the refused
/// code held on it, if any.
pub(super) fn alg_pick(f: &Frame) -> Option<(bool, Option<u8>)> {
    let at = slot_addr(f.def, f.focus, &f.ctx)?;
    [AlgoParams::ALG_A, AlgoParams::ALG_B]
        .into_iter()
        .find(|&id| at == ParamAddr::new(BlockRef::Algo, id))
        .map(|id| {
            let held = f.held.filter(|s| s.held.addr().param == id);
            (id == AlgoParams::ALG_B, held.map(|s| s.held.code()))
        })
}

/// A cell's text of its param at display value `v`
/// (`cell_text::param_text`), out of line as it was: a caller builds no
/// `CellCx`. LEVEL reads the expression (CC 11) that plays it down: it is
/// saved nowhere, so nothing else on the panel says it (private #945). The
/// focus band keeps LEVEL's number, and says why.
#[inline(never)]
fn param_text(f: &Frame, i: usize, view: &View, v: f32) -> FmtBuf {
    if let Some(by) = f.meters.expression().lowered()
        && matches!(view, View::Param { addr, .. } if *addr == PART_LEVEL)
    {
        let mut buf = FmtBuf::new();
        core::fmt::Write::write_fmt(&mut buf, format_args!("EXP {}", by.get())).ok();
        return buf;
    }
    cell_text::param_text(&f.cell(), i, view, v)
}

/// The refused choice `view` shows in place of its value, if it is the cell.
#[inline(always)]
pub(super) fn held_on(f: &Frame, view: &View) -> Option<crate::ui::held::Held> {
    cell_text::held_on(f.held, view)
}

/// Fingerprint of the Mixer overview (quantized levels and pans, selection).
pub(super) fn strips_key(strips: &[viz::Strip], selected: usize) -> u32 {
    use core::hash::Hasher;
    let mut h = region::Fnv::new();
    h.write_usize(selected);
    for s in strips {
        h.write_u16(region::quantize(s.level));
        h.write_u16(region::quantize(s.pan + 1.0));
    }
    h.get()
}

/// The matrix page shows the selected amount through this display slot.
pub const MATRIX_AMOUNT_SLOT: usize = 4;

/// MIXER › PRT's LEVEL.
const PART_LEVEL: ParamAddr = ParamAddr::new(BlockRef::Part, crate::part::PartParams::LEVEL);
/// The filter LEVEL, whose cell (FLT › FX's INPUT) carries the clip LED.
const LEVEL: ParamAddr = ParamAddr::new(BlockRef::Filter, crate::params::FilterParams::LEVEL);
const PLACE: ParamAddr = ParamAddr::new(
    BlockRef::VoiceFx,
    crate::dsp::voice_fx::params::VoiceFxParams::PLACE,
);

/// The page's slot on filter param `id`: the Sound's, or on DRUM the pad's.
pub(super) fn filter_slot(f: &Frame, id: crate::block::ParamId) -> Option<usize> {
    (0..f.def.params.len()).find(|&i| {
        slot_addr(f.def, i, &f.ctx).is_some_and(|a| {
            a.param == id && matches!(a.block, BlockRef::Filter | BlockRef::PadFilter)
        })
    })
}
/// A DRUM pad's MACHINE: its cell keeps the name's last word.
const PAD_MACHINE: ParamAddr =
    ParamAddr::new(BlockRef::Pad, crate::dsp::drum::params::PadParams::MACHINE);
/// The widest value a cell draws before it runs into the next column's.
pub const CELL_VALUE_W: i32 = theme::CELL_COL_W - 4;

/// A pad's MACHINE in its cell (design rule: full words when they fit):
/// the name, else its last word, the instrument (`SNARE`, not `TONE
/// SNARE`), else the machine's short name (`BELL`: `COWBELL` ran into
/// LEVEL). The focus band reads it whole.
pub fn pad_machine_cell(m: crate::dsp::drum::types::PadMachine) -> &'static str {
    let crate::dsp::drum::types::PadMachine::Machine(m) = m else {
        return crate::dsp::drum::types::PadMachine::NONE_NAME;
    };
    let (name, short) = (
        crate::dsp::drum::laws::name(m),
        crate::dsp::drum::laws::short(m),
    );
    let fits = |t: &str| draw::text_width(&theme::FONT_VALUE, t, 0) <= CELL_VALUE_W;
    let last = name.rsplit(' ').next().unwrap_or(name);
    if fits(name) {
        name
    } else if fits(last) {
        last
    } else {
        short
    }
}

/// The LED's centre from the end of LEVEL's value, and above its baseline.
const LED_DX: i32 = 7;
const LED_RISE: i32 = 7;

/// The LED's redraw key: its fill on a page that draws it (FLT's viz, a
/// LEVEL cell), else 0.
pub fn led_key(f: &Frame) -> u32 {
    let shows = f.def.viz == VizType::FilterResponse
        || (0..f.def.params.len()).any(|i| view::view(f.def, i, &f.ctx).addr() == Some(LEVEL));
    if shows {
        region::quantize(f.clip) as u32
    } else {
        0
    }
}

/// Amount −127..127 as a 0..1 display value (0 at the centre).
pub fn amount_value(amount: i8) -> f32 {
    0.5 + amount as f32 / 254.0
}

/// Inverse of `amount_value`, rounded.
pub fn amount_of(v: f32) -> i8 {
    clampf(libm::roundf((v - 0.5) * 254.0), -127.0, 127.0) as i8
}

/// A cell's label: the spec's short form when the full one would outrun
/// the cell's bar into the next column.
fn cell_label(v: &View) -> &'static str {
    let label = v.label();
    match v.short() {
        Some(short)
            if crate::ui::draw::text_width(&theme::FONT_LABEL, label, theme::LABEL_TRACKING)
                > theme::CELL_BAR_W =>
        {
            short
        }
        _ => label,
    }
}
