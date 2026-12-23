// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `ed get <addr>`: `val <addr> <normalized> <stored> "<text>"`. The text
//! is the box's own (`cell_text::value_text`) from the cell that shows the
//! param under the Sound's panels now, a pad's under its own; a param no
//! cell shows now reads by its spec's format. Where the box shows a
//! refused choice dimmed in the cell (ADR 0151), a `held <addr>
//! <normalized> "<text>"` line follows: that choice, never stored.

use core::fmt::{self, Write};

use super::EdAddr;
use super::addr::{EdBlock, OrbitBlock, PadBlock, PartBlock};
use super::describe::num;
use super::lit::lit;
use super::pages::Pages;
use super::schema::{Round, Schema};
use crate::addr::{BlockRead, BlockRef};
use crate::dsp::drum::sound::RouteId;
use crate::dsp::drum::types::PadId;
use crate::dsp::rev::sync::FoldState;
use crate::project::{Part, PartId};
use crate::ui::UiState;
use crate::ui::block_def::{BlockDef, SlotBinding};
use crate::ui::cell_text::{self, CellCx, CellOwn};
use crate::ui::fmt::FmtBuf;
use crate::ui::held::{Held, Shown};
use crate::ui::view::{self, SlotCtx};
use chimera_engine::addr::BlockView;
use chimera_engine::params::EngineType;

/// The followed Part's engine.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.value.engine_of"))]
pub(super) fn engine_of(ui: &UiState) -> EngineType {
    ui.project().part(ui.active_part).sound.engine()
}

/// `at`'s values: the followed Part's Sound's block, its kit's, or pad
/// `n`'s (never the box's selected pad's); Part `n`'s mix or sends; a bus;
/// THEME, MIDI CONFIG or RANDOMIZE.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.value.block"))]
pub(super) fn block(ui: &UiState, at: EdBlock) -> Option<BlockView<'_>> {
    let kit = ui.project().kit(ui.active_part);
    match at {
        EdBlock::Part(n, PartBlock::Mix) => Some(BlockView::Plain(&ui.project().part(n).mix)),
        EdBlock::Part(n, PartBlock::Sends) => {
            ui.project().part(n).sound.params.block(BlockRef::Out)
        }
        EdBlock::Bus(b) => ui.project().read_part(ui.active_part).block(b.block()),
        EdBlock::Global(g) => crate::ui::ed_cue::global(ui, g),
        // The playing scene as it plays (ADR 0083), as ORBIT's pages read it.
        EdBlock::Orbit(o) => orbit_block(ui, o),
        EdBlock::Sound(s) => match s.get() {
            BlockRef::Kit => Some(BlockView::Plain(kit)),
            b => ui.params().block(b),
        },
        EdBlock::Pad(n, part) => {
            let pad = kit.pad(n);
            let s = pad.sound();
            Some(BlockView::Plain(match part {
                PadBlock::Pad => pad,
                PadBlock::Filter => s.filter(),
                PadBlock::Amp => s.amp(),
                PadBlock::Env => s.env(),
                PadBlock::Lfo => s.lfo(),
                PadBlock::Route(r) => s.routes().route(r),
            }))
        }
    }
}

/// ORBIT's block `o`: `live`'s chords or ring, or the song's tempo.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.value.orbit_block")
)]
fn orbit_block(ui: &UiState, o: OrbitBlock) -> Option<BlockView<'_>> {
    let song = ui.project().orbit();
    Some(BlockView::Plain(match o {
        OrbitBlock::Chords => &song.live().chords,
        OrbitBlock::Ring(r) => song.live().rings.get(usize::from(r.get()))?,
        OrbitBlock::Tempo => &song.bpm,
    }))
}

/// `a`'s stored value on the followed Part, a pad's on that pad.
#[cfg(any(test, feature = "test-support"))]
pub fn stored(ui: &UiState, a: EdAddr) -> Option<f32> {
    block(ui, a.at()).map(|b| b.get(a.id()))
}

/// What the followed Part's texts read beside the bits, as the editor
/// sees it: on DRUM, pad 1 and route 1, never the box's selected pad, so
/// choosing a pad on the box moves no text.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.value.text_ctx"))]
pub(super) fn text_ctx(ui: &UiState, own: &CellOwn) -> SlotCtx {
    pad_ctx(ui, own, PadId::ALL[0], RouteId::ALL[0])
}

/// The context pad `n`'s cells read under, its route `r` selected. Off
/// DRUM, the live context.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.value.pad_ctx"))]
fn pad_ctx(ui: &UiState, own: &CellOwn, n: PadId, r: RouteId) -> SlotCtx {
    match engine_of(ui) {
        EngineType::Drum => own
            .ctx
            .on_kit(ui.project().kit(ui.active_part), n)
            .on_route(r)
            .on_drum(),
        EngineType::Algo
        | EngineType::Modal
        | EngineType::Tape
        | EngineType::Va
        | EngineType::Prism => own.ctx,
    }
}

/// The context `a`'s cell reads under: a pad's its own; the Sound's the
/// followed Part's; a Part's, a bus's and the rest the live one (their
/// cells read no Sound).
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.value.ctx_for"))]
fn ctx_for(ui: &UiState, own: &CellOwn, a: EdAddr) -> SlotCtx {
    match a.at() {
        EdBlock::Pad(n, PadBlock::Route(r)) => pad_ctx(ui, own, n, r),
        EdBlock::Pad(n, _) => pad_ctx(ui, own, n, RouteId::ALL[0]),
        EdBlock::Sound(_) => text_ctx(ui, own),
        // A ring's cells read the ring, as its round's pages do.
        EdBlock::Orbit(OrbitBlock::Ring(r)) => {
            let mut c = own.ctx;
            c.ring = r;
            c
        }
        EdBlock::Part(..)
        | EdBlock::Bus(_)
        | EdBlock::Global(_)
        | EdBlock::Orbit(OrbitBlock::Chords | OrbitBlock::Tempo) => own.ctx,
    }
}

/// The Part whose cell shows `a`: a Part's own, else the followed one.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.value.part_of"))]
pub(super) fn part_of(ui: &UiState, a: EdAddr) -> PartId {
    a.at().part().unwrap_or(ui.active_part)
}

/// The rounds a page shows `a` on, in the order `find` tries them: a
/// pad's its pad's; the Sound's the Part's pages, then pad 1's (a Sound
/// cell on a pad page reads the same on every pad); a Part's its round of
/// the mixer, then of SETTINGS (TUNING, LIVE SNAP); a bus the mixer's
/// shared pages; a global SETTINGS' shared pages, then Part 1's (TUNING's
/// TUNE reads the same in every round); ORBIT's chords and tempo its
/// shared pages, a ring its round.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.value.homes"))]
fn homes(engine: EngineType, a: EdAddr) -> [Option<Pages>; 2] {
    let e = Schema::Engine(engine);
    match a.at() {
        EdBlock::Pad(p, _) => [Some(Pages::round(e, Round::Pad(p))), None],
        EdBlock::Sound(_) => [
            Some(Pages::round(e, Round::Shared)),
            Some(Pages::round(e, Round::Pad(PadId::ALL[0]))),
        ],
        EdBlock::Part(n, _) => [
            Some(Pages::round(Schema::Mixer, Round::Part(n))),
            Some(Pages::round(Schema::Settings, Round::Part(n))),
        ],
        EdBlock::Bus(_) => [Some(Pages::round(Schema::Mixer, Round::Shared)), None],
        EdBlock::Global(_) => [
            Some(Pages::round(Schema::Settings, Round::Shared)),
            Some(Pages::round(Schema::Settings, Round::Part(PartId::ALL[0]))),
        ],
        EdBlock::Orbit(OrbitBlock::Ring(r)) => {
            [Some(Pages::round(Schema::Orbit, Round::Ring(r))), None]
        }
        EdBlock::Orbit(OrbitBlock::Chords | OrbitBlock::Tempo) => {
            [Some(Pages::round(Schema::Orbit, Round::Shared)), None]
        }
    }
}

/// Where a page shows `a` now: the page, its slot and the context it
/// reads under.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.value.find"))]
pub(super) fn find(
    ui: &UiState,
    own: &CellOwn,
    a: EdAddr,
) -> Option<(&'static BlockDef, usize, SlotCtx)> {
    let ctx = ctx_for(ui, own, a);
    for pages in homes(engine_of(ui), a).into_iter().flatten() {
        if let Some((def, i)) = slot_in(pages, a, &ctx) {
            return Some((def, i, ctx));
        }
    }
    None
}

/// The first page of `pages` with a slot that shows `a` under `ctx`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.value.slot_in"))]
fn slot_in(pages: Pages, a: EdAddr, ctx: &SlotCtx) -> Option<(&'static BlockDef, usize)> {
    for (def, round) in pages {
        let mut i = 0;
        while i < def.params.len() {
            let shown = view::view(def, i, ctx).addr();
            if shown.and_then(|c| EdAddr::shown(c, round)) == Some(a) {
                return Some((def, i));
            }
            i += 1;
        }
    }
    None
}

/// The Part a cell's text reads for `a`: its own Part's on a Part's round.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.value.cell_part"))]
fn cell_part(ui: &UiState, a: EdAddr) -> &Part {
    ui.project().part(part_of(ui, a))
}

/// What `ed get` and `ed since` say of an address: its `val` line and,
/// where the box shows a refused choice dimmed in its cell, its `held`
/// line.
pub(super) struct Reading {
    pub(super) norm: f32,
    pub(super) stored: f32,
    pub(super) text: FmtBuf,
    /// The refused choice's place and text.
    pub(super) held: Option<(f32, FmtBuf)>,
}

/// The refused choice `shown` (`UiState::held_choice`, the focused
/// cell's) if it is `a`'s cell: on the followed Part and, a pad's CHOKE,
/// on its pad.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.value.dimmed"))]
pub(super) fn dimmed(shown: Option<Shown>, ui: &UiState, addr: EdAddr) -> Option<Shown> {
    let dim = shown?;
    let on = match (addr.at(), dim.held) {
        (EdBlock::Pad(pad, _), Held::Choke(choke)) => pad == choke.pad,
        (EdBlock::Pad(..), _) | (_, Held::Choke(_)) => false,
        (EdBlock::Part(part, _), _) => part == ui.active_part,
        _ => true,
    };
    if on && addr.param() == dim.held.addr() {
        Some(dim)
    } else {
        None
    }
}

/// What `ed get` and `ed since`'s lines say of an address: its place, the
/// stored value and the box's own text, and the refused choice `shown`
/// the box dims in its cell, if it is this one's. One path, so a since
/// line and a get never disagree. `None` for an address the Part's Sound
/// doesn't hold (not its engine's, or a block it lacks). The value is the
/// Sound's stored one, as the unit holds it; the refused choice is never
/// stored.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.value.reading"))]
pub(super) fn reading(
    addr: EdAddr,
    ui: &UiState,
    own: &CellOwn,
    delay: FoldState,
    shown: Option<Shown>,
) -> Option<Reading> {
    if !addr.at().reachable(engine_of(ui)) {
        return None;
    }
    let blk = block(ui, addr.at())?;
    let spec = addr.param().spec()?;
    let (stored, norm) = (blk.get(addr.id()), blk.normalized(addr.id()));
    // The delay's note at the fold the answer read (`since::ClockSeen`),
    // not the meter's now: its text and `since`'s decision agree (private #1059).
    if addr.param() == crate::ui::view::DELAY_NOTE {
        let mut text = FmtBuf::new();
        crate::ui::delay_sync::note_text_at(&mut text, norm, delay);
        return Some(Reading {
            norm,
            stored,
            text,
            held: None,
        });
    }
    let (text, held) = match find(ui, own, addr) {
        Some((def, i, ctx)) => {
            let cx = CellCx {
                ctx: &ctx,
                part: cell_part(ui, addr),
                ..ui.cell_cx(def, own)
            };
            let text = cell_text::value_text(&cx, i, norm);
            let held = dimmed(shown, ui, addr).map(|dim| {
                let place = spec.normalize(f32::from(dim.held.code()));
                let cx = CellCx {
                    held: &Some(dim),
                    ..cx
                };
                (place, cell_text::value_text(&cx, i, place))
            });
            (text, held)
        }
        None => (
            cell_text::fmt_text(Some(addr.param()), spec.fmt, norm),
            None,
        ),
    };
    Some(Reading {
        norm,
        stored,
        text,
        held,
    })
}

/// TAPE's SOURCE as the box reads it, if the followed engine shows one.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.value.source_text")
)]
pub(super) fn source_text(ui: &UiState, own: &CellOwn) -> Option<FmtBuf> {
    let ctx = text_ctx(ui, own);
    for (def, _) in Pages::round(Schema::Engine(engine_of(ui)), Round::Shared) {
        let mut i = 0;
        while let Some(s) = def.params.get(i) {
            if let SlotBinding::Source = s.binding {
                let cx = CellCx {
                    ctx: &ctx,
                    ..ui.cell_cx(def, own)
                };
                return Some(cell_text::value_text(&cx, i, 0.0));
            }
            i += 1;
        }
    }
    None
}

/// The answer but for the closing `OK`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.value.get"))]
pub(super) fn get(addr: EdAddr, ui: &UiState, w: &mut dyn Write) -> Option<fmt::Result> {
    let fold = crate::meter::delay_fold();
    let read = reading(addr, ui, &ui.cell_own(), fold, ui.held_choice())?;
    Some(line(addr, &read, w))
}

/// `val <addr> <normalized> <stored> "<text>"`, newline-ended, then `held
/// <addr> <normalized> "<text>"` if the box dims a refused choice there.
/// The stored value reads back as itself (`exact::stored`, private #1035);
/// the normalized one, a display's place, keeps `num`'s seven decimals.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.value.line"))]
pub(super) fn line(addr: EdAddr, read: &Reading, out: &mut dyn Write) -> fmt::Result {
    out.write_str(VAL.get())?;
    addr.write(out)?;
    out.write_char(' ')?;
    num(out, read.norm)?;
    out.write_char(' ')?;
    super::exact::stored(out, read.stored)?;
    super::lit::quoted(out, read.text.as_str())?;
    if let Some((place, text)) = &read.held {
        out.write_str(HELD.get())?;
        addr.write(out)?;
        out.write_char(' ')?;
        num(out, *place)?;
        super::lit::quoted(out, text.as_str())?;
    }
    Ok(())
}

lit!(
    /// A value's line's head.
    VAL = "val "
);
lit!(
    /// A refused choice's line's head (ADR 0151).
    HELD = "held "
);
