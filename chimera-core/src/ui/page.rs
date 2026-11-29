// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::addr::{BlockRead, Blocks, Op, ParamAddr};
use crate::ui::block_def::{BlockDef, SlotBinding};
#[cfg(any(debug_assertions, feature = "test-support"))]
use crate::ui::block_registry::{self as reg, DEMO_BLOCKS};
use crate::ui::nav::Location;

pub use crate::block::ValFmt;

/// Layout mode for a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageLayout {
    /// One large visualization + 3x2 parameter grid below.
    BigViz,
    /// Focus band, viz band, and a 3x2 grid of independent parameter cells.
    CellGrid,
    /// Mod matrix grid — source×destination routing table.
    Matrix,
}

/// Pages still driven by `PageId`: SETTINGS leaves and DEMO pages whose
/// slots bind nothing (spec §5). Every other page is a `PageKey::Part`,
/// driven by its `BlockDef` slot bindings (`ui::part_page`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageId {
    /// A leaf page with no bound slots, by `BlockDef::id`: the pages read
    /// no values, so only the def tells them apart.
    System(u16),
    /// A DEMO page, by `BlockDef::id`: debug builds and tests, as the
    /// tree's DEMO rows.
    #[cfg(any(debug_assertions, feature = "test-support"))]
    Demo(u16),
}

/// Page identity for the renderer and dirty-region tracking (spec §5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageKey {
    /// A slot-bound page by `BlockDef::id` (defs like FILTER are shared
    /// across chains), with the operator selection so a selection change
    /// redraws the page.
    Part { def: u16, op: Op },
    /// Leaf and DEMO pages with no bound slots.
    Legacy(PageId),
}

impl PageKey {
    /// `def` is the page shown at `at`.
    pub fn from_location(at: Location, def: &BlockDef, sel_op: Op) -> Self {
        match PageId::from_location(at, def) {
            Some(page) => PageKey::Legacy(page),
            None => PageKey::Part {
                def: def.id,
                op: sel_op,
            },
        }
    }
}

impl PageId {
    /// The legacy page `def` at `at`; `None` off SETTINGS and on a page
    /// whose slots are bound (THEME, CHANNELS, the glyph pages).
    pub fn from_location(at: Location, def: &BlockDef) -> Option<Self> {
        at.settings()?.at_leaf()?;
        Self::of_leaf(def)
    }

    /// The legacy page leaf page `def` is; `None` when its slots are bound.
    pub fn of_leaf(def: &BlockDef) -> Option<Self> {
        if def
            .params
            .iter()
            .any(|s| !matches!(s.binding, SlotBinding::Legacy(_) | SlotBinding::Empty))
        {
            return None;
        }
        #[cfg(any(debug_assertions, feature = "test-support"))]
        if DEMO_BLOCKS.iter().any(|b| core::ptr::eq(b.def, def)) {
            return Some(PageId::Demo(def.id));
        }
        Some(PageId::System(def.id))
    }

    /// The parameter bound to encoder `idx` on this page, if any.
    pub fn binding(&self, idx: usize) -> Option<ParamAddr> {
        self.table().get(idx).copied()
    }

    /// The page's encoder bindings: a DEMO page's borrowed params, none
    /// on any other leaf.
    fn table(&self) -> &'static [ParamAddr] {
        match *self {
            #[cfg(any(debug_assertions, feature = "test-support"))]
            PageId::Demo(id) if id == reg::DEMO_WAVES.id => &demo::DEMO_WAVES,
            #[cfg(any(debug_assertions, feature = "test-support"))]
            PageId::Demo(id) if id == reg::DEMO_SHAPES.id => &demo::DEMO_SHAPES,
            #[cfg(any(debug_assertions, feature = "test-support"))]
            PageId::Demo(id) if id == reg::DEMO_MOTION.id => &demo::DEMO_MOTION,
            #[cfg(any(debug_assertions, feature = "test-support"))]
            PageId::Demo(id) if id == reg::DEMO_FM.id => &demo::DEMO_FM,
            _ => &[],
        }
    }

    /// Read 6 normalized (0..1) encoder values from params for this page.
    pub fn read_values(&self, params: &impl BlockRead) -> [f32; 6] {
        core::array::from_fn(|i| {
            self.binding(i)
                .and_then(|a| Some(params.block(a.block)?.normalized(a.param)))
                .unwrap_or(0.0)
        })
    }

    /// Apply an encoder delta: `delta` ticks of the bound param's spec step.
    pub fn apply_encoder(&self, idx: usize, delta: i8, params: &mut impl Blocks) {
        if let Some(a) = self.binding(idx)
            && let Some(mut b) = params.block_mut(a.block)
        {
            b.nudge(a.param, delta);
        }
    }

    /// A pushed encoder's turn: the bound param fine (ADR 0140).
    #[cfg(feature = "push-encoders")]
    pub fn fine_encoder(&self, idx: usize, delta: i8, params: &mut impl Blocks) {
        if let Some(a) = self.binding(idx)
            && let Some(mut b) = params.block_mut(a.block)
        {
            crate::block::nudge_fine(&mut *b, a.param, delta);
        }
    }

    /// No pushes in this build: never called, a plain turn.
    #[cfg(not(feature = "push-encoders"))]
    pub fn fine_encoder(&self, idx: usize, delta: i8, params: &mut impl Blocks) {
        self.apply_encoder(idx, delta, params);
    }

    /// Shift+encoder: snap to the coarse points of the bound param's format.
    pub fn snap_encoder(&self, idx: usize, delta: i8, params: &mut impl Blocks) {
        if let Some(a) = self.binding(idx)
            && let Some(mut b) = params.block_mut(a.block)
        {
            b.snap(a.param, delta);
        }
    }
}

/// DEMO pages' encoders, params borrowed from several blocks (spec §5:
/// `envelopes[1]` is addressed as `Env(Env2)`).
#[cfg(any(debug_assertions, feature = "test-support"))]
mod demo {
    use crate::addr::{BlockRef, Op, ParamAddr};
    use crate::dsp::algo::params::{AlgoOpParams, AlgoParams};
    use crate::dsp::modulator::EnvSlot;
    use crate::dsp::voice_fx::params::VoiceFxParams;
    use crate::params::{EnvParams, FilterParams, OutParams};

    pub(super) const DEMO_WAVES: [ParamAddr; 6] = [
        ParamAddr::new(BlockRef::VoiceFx, VoiceFxParams::P1),
        ParamAddr::new(BlockRef::VoiceFx, VoiceFxParams::P2),
        ParamAddr::new(BlockRef::VoiceFx, VoiceFxParams::P3),
        ParamAddr::new(BlockRef::VoiceFx, VoiceFxParams::MIX),
        ParamAddr::new(BlockRef::Filter, FilterParams::RESONANCE),
        ParamAddr::new(BlockRef::Out, OutParams::PAN),
    ];
    pub(super) const DEMO_SHAPES: [ParamAddr; 6] = [
        ParamAddr::new(BlockRef::Out, OutParams::VOLUME),
        ParamAddr::new(BlockRef::Filter, FilterParams::CUTOFF),
        ParamAddr::new(BlockRef::Out, OutParams::PAN),
        ParamAddr::new(BlockRef::Filter, FilterParams::LEVEL),
        ParamAddr::new(BlockRef::Filter, FilterParams::RESONANCE),
        ParamAddr::new(BlockRef::VoiceFx, VoiceFxParams::MIX),
    ];
    pub(super) const DEMO_MOTION: [ParamAddr; 6] = [
        ParamAddr::new(BlockRef::Env(EnvSlot::Env1), EnvParams::ATTACK),
        ParamAddr::new(BlockRef::Env(EnvSlot::Env1), EnvParams::DECAY),
        ParamAddr::new(BlockRef::Env(EnvSlot::Env1), EnvParams::SUSTAIN),
        ParamAddr::new(BlockRef::Env(EnvSlot::Env1), EnvParams::RELEASE),
        ParamAddr::new(BlockRef::Env(EnvSlot::Env2), EnvParams::ATTACK),
        ParamAddr::new(BlockRef::Env(EnvSlot::Env2), EnvParams::DECAY),
    ];
    pub(super) const DEMO_FM: [ParamAddr; 4] = [
        ParamAddr::new(BlockRef::Algo, AlgoParams::ALG_A),
        ParamAddr::new(BlockRef::AlgoOp(Op::A), AlgoOpParams::FEEDBACK),
        ParamAddr::new(BlockRef::AlgoOp(Op::B), AlgoOpParams::FEEDBACK),
        ParamAddr::new(BlockRef::AlgoOp(Op::C), AlgoOpParams::FEEDBACK),
    ];
}
