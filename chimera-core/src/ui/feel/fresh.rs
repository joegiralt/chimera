// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A push's default (ADR 0389, chimera#62): what a fresh Sound holds at a cell
//! once the Part's choices are made in it. A choice (a TYPE, FX, MODEL,
//! an ENV's MODE, a pad's MACHINE) moves other cells' defaults: MODE is
//! the TYPE's, PLACE the FX's, a machine's knobs its own. So the fresh
//! Sound is INIT on the Part's engine and the selected pad's INIT, with
//! every choice but the pushed cell's own set as the Part has it, through
//! the writes a turn makes (`set`, then WALK's `machine_edit`).

use crate::addr::{BlockRead, BlockRef, BlockView, BlockViewMut, Blocks, ParamAddr};
use crate::block::{Block, ParamId, ParamKind};
use crate::dsp::drum::sound::RouteId;
use crate::dsp::drum::types::{Kit, Pad, PadId};
use crate::dsp::modulator::EnvSlot;
use crate::params::{EngineType, ParamSnapshot};
use crate::preset::Sound;
use crate::project::PartId;

/// The Part a push reads its choices from.
#[derive(Clone, Copy)]
pub struct Now<'a> {
    /// The Part's blocks, its Sound's and its selected pad's among them.
    pub blocks: &'a dyn BlockRead,
    pub engine: EngineType,
    /// The selected pad: a pad cell's fresh one.
    pub pad: PadId,
}

/// A fresh Sound's blocks and a fresh pad's.
struct Fresh {
    sound: ParamSnapshot,
    pad: Pad,
}

impl BlockRead for Fresh {
    fn block(&self, which: BlockRef) -> Option<BlockView<'_>> {
        let pad = self.pad.sound();
        Some(BlockView::Plain(match which {
            BlockRef::Pad => &self.pad,
            BlockRef::PadFilter => pad.filter(),
            BlockRef::PadAmp => pad.amp(),
            BlockRef::PadEnv => pad.env(),
            BlockRef::PadLfo => pad.lfo(),
            BlockRef::PadRoute(route) => pad.routes().route(route),
            BlockRef::Modal
            | BlockRef::TapeEngine
            | BlockRef::Va
            | BlockRef::Algo
            | BlockRef::AlgoOp(_)
            | BlockRef::PrismTone(_)
            | BlockRef::PrismMod(_)
            | BlockRef::Filter
            | BlockRef::VoiceFx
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
            | BlockRef::Theme
            | BlockRef::Midi
            | BlockRef::PartMix(_)
            | BlockRef::OrbitChords
            | BlockRef::OrbitRing(_)
            | BlockRef::Tempo
            | BlockRef::Random
            | BlockRef::Kit => return self.sound.block(which),
        }))
    }
}

impl Blocks for Fresh {
    fn block_mut(&mut self, which: BlockRef) -> Option<BlockViewMut<'_>> {
        let pad = &mut self.pad;
        Some(BlockViewMut::Plain(match which {
            BlockRef::Pad => pad,
            BlockRef::PadFilter => pad.sound_mut().filter_mut(),
            BlockRef::PadAmp => pad.sound_mut().amp_mut(),
            BlockRef::PadEnv => pad.sound_mut().env_mut(),
            BlockRef::PadLfo => pad.sound_mut().lfo_mut(),
            BlockRef::PadRoute(route) => pad.sound_mut().routes_mut().route_mut(route),
            BlockRef::Modal
            | BlockRef::TapeEngine
            | BlockRef::Va
            | BlockRef::Algo
            | BlockRef::AlgoOp(_)
            | BlockRef::PrismTone(_)
            | BlockRef::PrismMod(_)
            | BlockRef::Filter
            | BlockRef::VoiceFx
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
            | BlockRef::Theme
            | BlockRef::Midi
            | BlockRef::PartMix(_)
            | BlockRef::OrbitChords
            | BlockRef::OrbitRing(_)
            | BlockRef::Tempo
            | BlockRef::Random
            | BlockRef::Kit => return self.sound.block_mut(which),
        }))
    }
}

/// Every block a fresh Sound or pad may hold: `BlockRef::ALL` and the
/// pad's, TAPE's engine first, so a MODEL's ENV 1 writes come before ENV
/// 1's own choices, as a Sound made from its MODEL up has them.
fn blocks() -> impl Iterator<Item = BlockRef> {
    let pad = [
        BlockRef::Pad,
        BlockRef::PadFilter,
        BlockRef::PadAmp,
        BlockRef::PadEnv,
        BlockRef::PadLfo,
    ];
    core::iter::once(BlockRef::TapeEngine)
        .chain(
            BlockRef::ALL
                .into_iter()
                .filter(|&block| block != BlockRef::TapeEngine),
        )
        .chain(pad)
        .chain(RouteId::ALL.map(BlockRef::PadRoute))
}

/// `at` on a fresh Sound under the choices of `ui`'s active Part.
pub(super) fn default_on(ui: &crate::ui::UiState, at: ParamAddr) -> Option<f32> {
    default_in(ui, ui.active_part, at)
}

/// `at` on a fresh Sound under Part `part`'s choices, a pad cell's its
/// selected pad's: a push's default, and `ed set <addr> default`'s.
pub fn default_in(ui: &crate::ui::UiState, part: PartId, at: ParamAddr) -> Option<f32> {
    let now = Now {
        blocks: &ui.read(part),
        engine: ui.project.part(part).sound.engine(),
        pad: ui.project.selected_pad(part),
    };
    default_at(now, at)
}

/// `at` on a fresh Sound under `now`'s choices; `None` where a fresh Sound
/// holds no such cell (the mix, the FX, SETTINGS), whose spec's default
/// stands. The choices replayed are the stored ones, the Sound's state: a
/// live view (ENV's FORM) is its stored slot's, and that slot is the
/// pushed cell too.
pub fn default_at(now: Now<'_>, at: ParamAddr) -> Option<f32> {
    let mut fresh = Fresh {
        sound: Sound::init(now.engine).params,
        pad: Kit::default_pad(now.pad),
    };
    let live = !fresh.block(at.block)?.spec(at.param)?.stored;
    for block in blocks() {
        let (Some(from), Some(mut to)) = (now.blocks.block(block), fresh.block_mut(block)) else {
            continue;
        };
        let env1 = replay(&*from, &mut *to, block, at, live);
        if let Some(mut env) = fresh.block_mut(BlockRef::Env(EnvSlot::Env1)) {
            for &(id, value) in env1 {
                env.set(id, value);
            }
        }
    }
    fresh.block(at.block).map(|held| held.get(at.param))
}

/// `from`'s stored choices on `block` written into `to` as a turn
/// writes them, but the pushed cell `at` and, where `at` is a `live`
/// view, the slots it writes; the ENV 1 writes a TAPE MODEL makes.
fn replay(
    from: &dyn Block,
    to: &mut dyn Block,
    block: BlockRef,
    at: ParamAddr,
    live: bool,
) -> &'static [(ParamId, f32)] {
    let mut env1: &'static [(ParamId, f32)] = &[];
    for spec in to.specs() {
        let cell = ParamAddr::new(block, spec.id);
        if spec.kind != ParamKind::Enum || !spec.stored || cell == at {
            continue;
        }
        if live && block == at.block && moves(to, at.param, spec.id) {
            continue;
        }
        let before = to.get(spec.id);
        to.set(spec.id, from.get(spec.id));
        let writes = crate::ui::walk::machine_edit_in(cell, before, to);
        if !writes.is_empty() {
            env1 = writes;
        }
    }
    env1
}

/// Whether writing the live view `view` moves `id` on `block`: written to
/// another value and back, which a view's write leaves as it was.
fn moves(block: &mut dyn Block, view: ParamId, id: ParamId) -> bool {
    let Some(spec) = block.spec(view) else {
        return false;
    };
    // Exact: a stored value either moved or it didn't.
    let (was, at) = (block.get(view), block.get(id).to_bits());
    let other = if was.to_bits() == spec.min.to_bits() {
        spec.max
    } else {
        spec.min
    };
    block.set(view, other);
    let moved = block.get(id).to_bits() != at;
    block.set(view, was);
    moved
}
