// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `ed describe <SCHEMA> <page>`: one page's static schema, from the
//! schema's chain and the box's own cell resolver (`view::view`), never the
//! Sound. A page lists its panels, each a variant of what a cell resolves
//! against (`FILTER LADDER`, `ENV1 B-LFO`, `OP3 FORMANT`, `PAD3_MCH TOM`,
//! `REVERB HALL`); `-` for cells no variant changes.
//!
//! ```text
//! page <n> <LABEL> of <count>
//! crumb "<LIST>" "<ROW>"                   (SETTINGS' pages: the tree's crumbs)
//! panel <name> <variant>
//! param <addr> "<label>" <cont|stepped|choice|toggle> <lin|oct> <min> <max> <step> <default> <flags>
//! opt <addr> <index> "<name>"
//! route "<cell label>" <cell> <route|keybd>
//! source "<cell label>"
//! act "<cell label>" <CELL>               (ORBIT's own cells: `orbit::act_line`)
//! ```
//!
//! `flags` is `m` (a MIDI map may target it), `d` (a mod destination),
//! both, or `-` (ADR 0289). `stepped` is a number the box stores only on
//! multiples of `step` (`ParamSpec::quantize`), `cont` any number in range
//! (ADR 0306).
//!
//! ALGO's chain is `ALGO_FORMANT_CHAIN`, so the editor has every page any
//! operator mix can show. On DRUM a page that edits the pad is described
//! once a pad (`PAD3_KIT`), on the mixer one that edits the Part once a
//! Part (`PART3_PRT`), after the shared pages (ADR 0285, 0289).

use core::fmt::{self, Write};

use super::EdAddr;
use super::addr::{EdBlock, PadBlock};
use super::lit::{PANEL, QUOTE, QUOTE_SHUT, SOURCE, UNQUOTE, lit, quoted, text, uint};
use super::schema::{Round, Schema};
use crate::addr::{BlockRef, Op, ParamAddr, Tone};
use crate::block::{Block, ParamKind, ParamSpec, Scale, ValFmt};
use crate::dsp::algo::kinds::OpKind;
use crate::dsp::algo::waves::WaveId;
use crate::dsp::delay::DelaySync;
use crate::dsp::drum::params::KitParams;
use crate::dsp::drum::sound::RouteId;
use crate::dsp::drum::types::Kit;
use crate::dsp::drum::types::PadId;
use crate::dsp::modal::ResonatorMode;
use crate::dsp::modulator::{EnvForm, EnvSlot, EnvSpeed, Func, LfoForm, LfoSlot};
use crate::params::{EngineType, FilterParams};
use crate::preset::Sound;
use crate::ui::block_def::{BlockDef, SlotBinding};
use crate::ui::view::{self, EnvKind, LfoKind, SlotCtx};
use chimera_engine::addr::{BlockRead, BlockView};
use chimera_engine::midi_map::Mappable;

use super::pages::{Pages, schema_pages};
pub use super::pages::{chain, page_at, pages};

mod groups;
mod variants;

use groups::group_at;
use variants::variant_token;
pub use variants::{
    delay_variant, env_variant, filter_variant, fx_variant, lfo_variant, machine_variant,
    modal_variant, op_variant, reverb_variant, tape_variant,
};

/// One of each panel `env_panel` and friends tell apart.
const ENVS: [EnvKind; 7] = [
    EnvKind::A(EnvSpeed::Fast),
    EnvKind::A(EnvSpeed::Med),
    EnvKind::A(EnvSpeed::Slow),
    EnvKind::B(Func::Env(EnvForm::Ad)),
    EnvKind::B(Func::Lfo(LfoForm::Free)),
    EnvKind::B(Func::Lfo(LfoForm::Lfv)),
    EnvKind::B(Func::Burst(EnvForm::Ad)),
];
const LFOS: [LfoKind; 3] = [
    LfoKind::Classic,
    LfoKind::Func(LfoForm::Free),
    LfoKind::Func(LfoForm::Lfv),
];
const OPS: [OpKind; 3] = [OpKind::Table(WaveId::W1), OpKind::Formant, OpKind::Noise];
/// MODAL's models, in MODEL's order (`ResonatorMode::from_u8`).
pub const MODELS: [ResonatorMode; 4] = [
    ResonatorMode::String,
    ResonatorMode::Modal,
    ResonatorMode::Bowed,
    ResonatorMode::Sympathetic,
];

/// A cell of a panel: a parameter under the cell's label, a FLT › MOD
/// route knob (the matrix cell it views, ADR 0289), TAPE's SOURCE,
/// read-only, or one of ORBIT's own cells, a command's job.
enum Cell {
    Param {
        addr: EdAddr,
        label: &'static str,
        fmt: ValFmt,
    },
    Route(&'static str, crate::ui::filter_panel::RouteView),
    Source(&'static str),
    Act(crate::ui::orbit::OrbitCell),
}

/// `a`'s range: a filter's is its kind's (`FilterParams::spec`), MODE's
/// names and count differ by kind.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.spec_under")
)]
pub(super) fn spec_under(a: ParamAddr, ctx: &SlotCtx) -> Option<&'static ParamSpec> {
    let kind = match a.block {
        BlockRef::Filter => ctx.kind,
        BlockRef::PadFilter => ctx.pad_kind,
        BlockRef::Modal
        | BlockRef::Algo
        | BlockRef::AlgoOp(_)
        | BlockRef::PrismTone(_)
        | BlockRef::PrismMod(_)
        | BlockRef::Env(_)
        | BlockRef::Lfo(_)
        | BlockRef::Out
        | BlockRef::Pitch
        | BlockRef::Chorus
        | BlockRef::Delay
        | BlockRef::Reverb
        | BlockRef::Tape
        | BlockRef::Comp
        | BlockRef::Part
        | BlockRef::PartMix(_)
        | BlockRef::Theme
        | BlockRef::OrbitChords
        | BlockRef::OrbitRing(_)
        | BlockRef::Tempo
        | BlockRef::Midi
        | BlockRef::Random
        | BlockRef::TapeEngine
        | BlockRef::Va
        | BlockRef::VoiceFx
        | BlockRef::Pad
        | BlockRef::Kit
        | BlockRef::PadAmp
        | BlockRef::PadEnv
        | BlockRef::PadLfo
        | BlockRef::PadRoute(_) => return a.spec(),
    };
    let mut f = FilterParams::default();
    f.set_kind(kind);
    Block::spec(&f, a.param)
}

/// What a param's control is: a named one picks by name; else `stepped`
/// where the box's `quantize` rounds it to its step, which the editor
/// snaps to (private #1055), `cont` where nothing does.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.kind_word")
)]
fn kind_word(fmt: ValFmt, kind: ParamKind) -> &'static str {
    match (names(fmt), kind) {
        (Some(["OFF", "ON"]), _) => TOGGLE.get(),
        (Some(_), _) => CHOICE.get(),
        (None, ParamKind::Continuous) => CONT.get(),
        (None, ParamKind::Stepped | ParamKind::Enum) => STEPPED.get(),
    }
}

/// A choice's names: `Names` is the one format that has them.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.describe.names"))]
pub(super) fn names(fmt: ValFmt) -> Option<&'static [&'static str]> {
    if let ValFmt::Names(n) = fmt {
        Some(n)
    } else {
        None
    }
}

/// How the value moves under a hand: in its unit, or in octaves.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.scale_word")
)]
fn scale_word(s: Scale) -> &'static str {
    match s {
        Scale::Linear => LIN.get(),
        Scale::Octaves => OCT.get(),
    }
}

impl Cell {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.describe.write"))]
    fn write(&self, ctx: &SlotCtx, init: Option<&Sound>, w: &mut dyn Write) -> fmt::Result {
        let (addr, label, fmt) = match *self {
            Cell::Route(label, r) => return super::route::knob_line(label, r, w),
            Cell::Source(label) => {
                w.write_str(SOURCE.get())?;
                text(w, label)?;
                return w.write_str(UNQUOTE.get());
            }
            Cell::Act(c) => return super::orbit::act_line(c, w),
            Cell::Param { addr, label, fmt } => (addr, label, fmt),
        };
        let Some(spec) = spec_under(addr.param(), ctx) else {
            return Ok(());
        };
        w.write_str(PARAM.get())?;
        addr.write(w)?;
        w.write_str(QUOTE.get())?;
        text(w, label)?;
        w.write_str(QUOTE_SHUT.get())?;
        w.write_str(kind_word(fmt, spec.kind))?;
        w.write_char(' ')?;
        w.write_str(scale_word(spec.scale))?;
        // The default is INIT's value where an engine's page lists it
        // (ADR 0337): the editor's double-click lands where INIT is.
        let default = init
            .and_then(|s| init_value(s, addr))
            .unwrap_or(spec.default);
        // Exact, as `ed get` prints (private #1035): the editor steps and
        // clamps on these bits.
        for v in [spec.min, spec.max, spec.step, default] {
            w.write_char(' ')?;
            super::exact::stored(w, v)?;
        }
        w.write_char(' ')?;
        flags(addr.param(), w)?;
        w.write_char('\n')?;
        for (i, name) in names(fmt).unwrap_or(&[]).iter().enumerate() {
            w.write_str(OPT.get())?;
            addr.write(w)?;
            w.write_char(' ')?;
            uint(w, u32::try_from(i).map_err(|_| fmt::Error)?)?;
            quoted(w, name)?;
        }
        Ok(())
    }
}

/// What else may target `a`: `m` a MIDI map (`Mappable`), `d` the mod
/// matrix (`modulatable`), `-` neither. Read from the box's own rules, so
/// MIDI MAP's and MTX's pickers need no list of their own.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.describe.flags"))]
fn flags(a: ParamAddr, w: &mut dyn Write) -> fmt::Result {
    let m = Mappable::new(a).is_some();
    let d = a.modulatable();
    if m {
        w.write_char('m')?;
    }
    if d {
        w.write_char('d')?;
    }
    if !m && !d {
        w.write_char('-')?;
    }
    Ok(())
}

/// `v` to seven decimals, trailing zeros dropped: a display's place
/// (`val`'s normalized value), never a stored one. Core's float `Display`
/// is 20 KB of bank 1 this module can't be placed out of.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.describe.num"))]
pub(super) fn num(w: &mut dyn Write, v: f32) -> fmt::Result {
    let mut whole = v.abs() as u32;
    let mut frac = ((v.abs() - whole as f32) * 1e7 + 0.5) as u32;
    if frac >= 10_000_000 {
        whole += 1;
        frac -= 10_000_000;
    }
    if v < 0.0 && (whole, frac) != (0, 0) {
        w.write_char('-')?;
    }
    uint(w, whole)?;
    if frac != 0 {
        // Seven places, zero-padded; the trailing zeros dropped.
        let mut digits = [b'0'; 7];
        let mut n = 7;
        for d in digits.iter_mut().rev() {
            *d += (frac % 10) as u8;
            frac /= 10;
        }
        while digits[n - 1] == b'0' {
            n -= 1;
        }
        w.write_char('.')?;
        for &d in &digits[..n] {
            w.write_char(char::from(d))?;
        }
    }
    Ok(())
}

/// What a cell's binding varies with: the axis a `Group` sets.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Axis {
    Fixed,
    Filter,
    Fx,
    Env(EnvSlot),
    Lfo(LfoSlot),
    Op(Op),
    Modal,
    Tape,
    Machine,
    Route,
    Reverb,
    Delay,
    /// PRISM's tone cells, a panel a tone.
    Tone,
}

/// The axis a cell bound `b` resolves on; `None` for a cell the editor
/// never shows (a selector). The selected ring's cells are fixed: a
/// ring's round names the ring (ADR 0289).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.axis_of")
)]
fn axis_of(b: SlotBinding) -> Option<Axis> {
    Some(match b {
        // The delay's TIME cell: the ms, or under SYNC the note (ADR 0302).
        SlotBinding::Param(a) if a == view::DELAY_TIME => Axis::Delay,
        SlotBinding::Param(_)
        | SlotBinding::Source
        | SlotBinding::SelectedRing(_)
        | SlotBinding::Orbit(_) => Axis::Fixed,
        SlotBinding::FilterPanel(_) | SlotBinding::PadFilterPanel(_) => Axis::Filter,
        SlotBinding::FxPanel(_) => Axis::Fx,
        SlotBinding::EnvPanel(s, _) => Axis::Env(s),
        SlotBinding::LfoPanel(s, _) => Axis::Lfo(s),
        SlotBinding::OpPanel(op, _) => Axis::Op(op),
        SlotBinding::ModalPanel(..) => Axis::Modal,
        SlotBinding::Machine(_) => Axis::Tape,
        SlotBinding::Knob(_) => Axis::Machine,
        SlotBinding::SelectedRoute(_) => Axis::Route,
        SlotBinding::ReverbPanel(..) => Axis::Reverb,
        // FAMILY and WAVE are the tone's ON and WAVE to the editor.
        SlotBinding::SelectedTone(..)
        | SlotBinding::Prism(
            crate::ui::prism::PrismCell::Family | crate::ui::prism::PrismCell::Wave,
        ) => Axis::Tone,
        SlotBinding::Empty
        | SlotBinding::SelectedOp(_)
        | SlotBinding::SelectOp
        | SlotBinding::SelectPad
        | SlotBinding::SelectRoute
        | SlotBinding::Prism(_)
        | SlotBinding::Legacy(_) => return None,
    })
}

lit!(
    /// The reverb's panel's name.
    REVERB = "REVERB"
);

lit!(
    /// The delay's TIME cell's panel's name.
    DELAY = "DELAY"
);

/// A panel's name, as `describe` lists it and `since` reports its
/// variant: one table for both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PanelName {
    Filter,
    Fx,
    Env(EnvSlot),
    Lfo(LfoSlot),
    Op(Op),
    Resonator,
    Machine,
    PadFilter(PadId),
    PadMachine(PadId),
    PadRoute(PadId, RouteId),
    Reverb,
    /// The delay's TIME cell, by its SYNC.
    Delay,
    /// A PRISM tone's cells.
    Tone(Tone),
    /// A page's own cells, a round's when it is one.
    Page(&'static str, Round),
}

impl PanelName {
    /// `panel <name> <variant>`, newline-ended: the one writer of the
    /// line, `describe`'s and `since`'s.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.describe.line"))]
    pub(super) fn line(self, variant: &str, w: &mut dyn Write) -> fmt::Result {
        w.write_str(PANEL.get())?;
        self.write(w)?;
        w.write_char(' ')?;
        variant_token(variant, w)?;
        w.write_char('\n')
    }

    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.describe.write.1")
    )]
    pub(super) fn write(self, w: &mut dyn Write) -> fmt::Result {
        let (round, name) = match self {
            PanelName::Filter => (Round::Shared, "FILTER"),
            PanelName::Fx => (Round::Shared, "FX"),
            PanelName::Env(s) => (Round::Shared, env_name(s)),
            PanelName::Lfo(s) => (Round::Shared, lfo_name(s)),
            PanelName::Op(o) => (Round::Shared, op_name(o)),
            PanelName::Resonator => (Round::Shared, "RESONATOR"),
            PanelName::Machine => (Round::Shared, "MACHINE"),
            PanelName::PadFilter(p) => (Round::Pad(p), "FLT"),
            PanelName::PadMachine(p) => (Round::Pad(p), "MCH"),
            PanelName::PadRoute(p, r) => {
                Round::Pad(p).prefix(w)?;
                w.write_str(ROUTE_NAME.get())?;
                return uint(w, u32::from(r.number()));
            }
            PanelName::Reverb => (Round::Shared, REVERB.get()),
            PanelName::Delay => (Round::Shared, DELAY.get()),
            PanelName::Tone(tone) => {
                Round::Shared.prefix(w)?;
                w.write_str(TONE_NAME.get())?;
                let name = crate::ui::prism::hints::TONE_NAMES
                    .get(tone.index())
                    .copied();
                return w.write_str(name.unwrap_or_default());
            }
            PanelName::Page(short, r) => (r, short),
        };
        round.prefix(w)?;
        w.write_str(name)
    }
}

#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.env_name")
)]
const fn env_name(s: EnvSlot) -> &'static str {
    match s {
        EnvSlot::Env1 => "ENV1",
        EnvSlot::Env2 => "ENV2",
        EnvSlot::Env3 => "ENV3",
    }
}

#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.lfo_name")
)]
const fn lfo_name(s: LfoSlot) -> &'static str {
    match s {
        LfoSlot::Lfo1 => "LFO1",
        LfoSlot::Lfo2 => "LFO2",
        LfoSlot::Lfo3 => "LFO3",
    }
}

#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.op_name")
)]
const fn op_name(o: Op) -> &'static str {
    match o {
        Op::A => "OP1",
        Op::B => "OP2",
        Op::C => "OP3",
        Op::D => "OP4",
        Op::E => "OP5",
        Op::F => "OP6",
    }
}

lit!(
    /// A PRISM tone's panel, before its letter, A–D: `TONEA`–`TONED`.
    TONE_NAME = "TONE"
);

lit!(
    /// A pad's route's panel, before its number, 1–4: `RT1`–`RT4`.
    ROUTE_NAME = "RT"
);

/// The delay's TIME cell's variants, in SYNC's option order: the
/// engine's list, in a static of this crate's so its bytes are bank 2's.
static DELAY_SYNCS: [DelaySync; DelaySync::ALL.len()] = DelaySync::ALL;

/// A `BlockRead` with no blocks: the context every param at its zero.
struct NoBlocks;

impl BlockRead for NoBlocks {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.describe.block"))]
    fn block(&self, _: BlockRef) -> Option<BlockView<'_>> {
        None
    }
}

/// The context describe resolves against before a group sets its axis:
/// DRUM's reads the pad's filter.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.base_ctx")
)]
fn base_ctx(s: Schema) -> SlotCtx {
    let c = SlotCtx::read(&NoBlocks, Op::A);
    match s {
        Schema::Engine(EngineType::Drum) => c.on_drum(),
        Schema::Engine(
            EngineType::Algo
            | EngineType::Modal
            | EngineType::Tape
            | EngineType::Va
            | EngineType::Prism,
        )
        | Schema::Mixer
        | Schema::Matrix(_)
        | Schema::Settings
        | Schema::Map
        | Schema::Orbit => c,
    }
}

/// `base` on round `r`: a ring's round reads its ring, as the box's
/// location selects it.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.round_ctx")
)]
fn round_ctx(base: SlotCtx, r: Round) -> SlotCtx {
    let mut c = base;
    if let Some(ring) = r.ring() {
        c.ring = ring;
    }
    c
}

/// `page`'s answer, but for the closing `OK`; `None` past the last page.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.describe")
)]
pub(super) fn describe(s: Schema, page: u8, w: &mut dyn Write) -> Option<fmt::Result> {
    if let Schema::Matrix(e) = s {
        return (page == 0).then(|| super::route::describe(e, w));
    }
    if let Schema::Map = s {
        return (page < schema_pages(s)).then(|| map_page(w));
    }
    let (def, round) = page_at(s, usize::from(page))?;
    let init = init_of(s);
    Some(write_page(s, def, round, page, init.as_ref(), w))
}

/// Every page of `s`, in order, into `w`: what `ed schema` hashes, so the
/// hash is describe's own bytes.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.describe_all")
)]
pub(super) fn describe_all(s: Schema, w: &mut dyn Write) -> fmt::Result {
    if let Schema::Matrix(e) = s {
        return super::route::describe(e, w);
    }
    if let Schema::Map = s {
        return match schema_pages(s) {
            0 => Ok(()),
            _ => map_page(w),
        };
    }
    let init = init_of(s);
    for (n, (def, round)) in Pages::all(s).enumerate() {
        let n = u8::try_from(n).map_err(|_| fmt::Error)?;
        write_page(s, def, round, n, init.as_ref(), w)?;
    }
    Ok(())
}

/// An engine's INIT Sound, what its pages' defaults read; none for the
/// shared schemas, whose defaults are their specs'.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.init_of")
)]
fn init_of(s: Schema) -> Option<Sound> {
    match s {
        Schema::Engine(e) => Some(Sound::init(e)),
        _ => None,
    }
}

/// What INIT stores at `a`: the Sound's block, or a pad's of the INIT kit
/// (`Kit::default_pad`, each pad its own); `None` off both.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.init_value")
)]
fn init_value(init: &Sound, a: EdAddr) -> Option<f32> {
    let id = a.id();
    match a.at() {
        EdBlock::Sound(b) => match b.get() {
            BlockRef::Kit => kit_value(None, PadBlock::Pad, id),
            b => init.params.block(b).map(|v| v.get(id)),
        },
        EdBlock::Pad(n, part) => kit_value(Some(n), part, id),
        _ => None,
    }
}

/// INIT kit's value: pad `n`'s block `part`, or the kit's own with no pad.
/// Out of line, so the pad is never on the Sound's frame.
#[inline(never)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.kit_value")
)]
fn kit_value(n: Option<PadId>, part: PadBlock, id: crate::block::ParamId) -> Option<f32> {
    let Some(n) = n else {
        // The kit's own: TONAL and VARIETY, read off `DEFAULT` at compile
        // time, no `Kit` built (`Kit::init` is bank 1's, and 964 B of frame).
        const TONAL: u8 = Kit::DEFAULT.tonal().code();
        const VARIETY: u8 = Kit::DEFAULT.variety().percent();
        return Some(match id {
            KitParams::TONAL => f32::from(TONAL),
            KitParams::VARIETY => f32::from(VARIETY),
            _ => 0.0,
        });
    };
    let pad = Kit::default_pad(n);
    let s = pad.sound();
    let b: &dyn Block = match part {
        PadBlock::Pad => &pad,
        PadBlock::Filter => s.filter(),
        PadBlock::Amp => s.amp(),
        PadBlock::Env => s.env(),
        PadBlock::Lfo => s.lfo(),
        PadBlock::Route(r) => s.routes().route(r),
    };
    Some(b.get(id))
}

/// MIDI MAP's page: the map's own, without `midi-map` never asked.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.map_page")
)]
fn map_page(w: &mut dyn Write) -> fmt::Result {
    #[cfg(feature = "midi-map")]
    return super::map::describe(w);
    #[cfg(not(feature = "midi-map"))]
    {
        let _ = w;
        Ok(())
    }
}

#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.write_page")
)]
fn write_page(
    s: Schema,
    def: &'static BlockDef,
    round: Round,
    page: u8,
    init: Option<&Sound>,
    w: &mut dyn Write,
) -> fmt::Result {
    w.write_str(PAGE.get())?;
    uint(w, u32::from(page))?;
    w.write_char(' ')?;
    round.prefix(w)?;
    w.write_str(def.short)?;
    w.write_str(OF.get())?;
    uint(w, u32::from(schema_pages(s)))?;
    w.write_char('\n')?;
    if let Schema::Settings = s
        && let Some(l) = super::settings::leaf_of(def)
    {
        super::settings::crumb(l, w)?;
    }
    let base = round_ctx(base_ctx(s), round);
    let mut g = 0;
    while let Some(group) = group_at(g) {
        g += 1;
        // A page with a cell on the group's axis lists the panel, cells
        // or none (FX OFF has no pots): the editor knows the variant.
        let mut on = false;
        for s in &def.params {
            on |= axis_of(s.binding) == Some(group.axis());
        }
        if !on {
            continue;
        }
        let Some(name) = group.name(def, round) else {
            continue;
        };
        group.write_head(name, w)?;
        let ctx = group.ctx(base);
        for i in 0..def.params.len() {
            if let Some(c) = group.cell(def, i, &ctx, round) {
                c.write(&ctx, init, w)?;
            }
        }
    }
    Ok(())
}

/// Note in `d` every param `describe` lists for `s`: `write_page`'s
/// walk, to a mask and not a writer.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.describe.mark_described")
)]
pub(super) fn mark_described(s: Schema, d: &mut super::since::Described) {
    for (def, round) in Pages::all(s) {
        let base = round_ctx(base_ctx(s), round);
        let mut g = 0;
        while let Some(group) = group_at(g) {
            g += 1;
            let ctx = group.ctx(base);
            for i in 0..def.params.len() {
                if let Some(Cell::Param { addr, .. }) = group.cell(def, i, &ctx, round) {
                    d.mark(addr);
                }
            }
        }
    }
}

lit!(A_FAST = "A-FAST");
lit!(A_MED = "A-MED");
lit!(A_SLOW = "A-SLOW");
lit!(B_ENV = "B-ENV");
lit!(B_LFV = "B-LFV");
lit!(B_LFO = "B-LFO");
lit!(B_BURST = "B-BURST");
lit!(FUNC_LFV = "FUNC-LFV");
lit!(FUNC = "FUNC");
lit!(TABLE = "TABLE");
lit!(TOGGLE = "toggle");
lit!(CHOICE = "choice");
lit!(CONT = "cont");
lit!(STEPPED = "stepped");
lit!(LIN = "lin");
lit!(OCT = "oct");
lit!(PARAM = "param ");
lit!(OPT = "opt ");
lit!(PAGE = "page ");
lit!(OF = " of ");
