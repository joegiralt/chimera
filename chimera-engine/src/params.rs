// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::addr::{BlockRead, BlockRef, BlockView, BlockViewMut, Blocks, ParamAddr};
use crate::block::DiskCode;
use crate::dsp::filter::{FilterKind, FilterMode, K2040Voice};
use crate::dsp::modulator::EnvType;
use crate::taps::JackPair;

mod env;
mod filter;
mod out;
mod pitch;

pub use env::{ENV_SPECS, EnvParams};
pub use filter::FILTER_SPECS;
pub use out::{INIT_VOLUME, OUT_SPECS, OutParams};
pub use pitch::{
    INIT_GLIDE_TIME, MUSICAL_LADDER, PITCH_SPECS, PitchParams, SNAP_NAMES, STEAL_NAMES, Snap,
    Steal, musical_step,
};

/// Parameters for one voice's filter.
#[derive(Clone, Copy, Debug)]
pub struct FilterParams {
    pub cutoff: f32,
    pub resonance: f32,
    /// The input level: `level_gain` (Cascadia-style, unity at ½).
    pub level: f32,
    /// Private: kept consistent with mode through set_kind and set_mode.
    kind: FilterKind,
    /// Private: `set_mode` keeps it in the kind's list (spec § 7).
    mode: FilterMode,
    /// The 2040's VOICE; kept, and inert, on the other types.
    pub voice: K2040Voice,
    /// STABILITY (ADR 0168): 1 identical voices, lower each voice's chip
    /// further apart. Read on the 2040 and LADDER; inert on the others.
    pub stability: f32,
    /// FB (private #393, ADR 0190): the filter's own output into its cutoff, −1..1;
    /// 0 none. Every TYPE.
    pub fb: f32,
    /// SEM's MODE (ADR 0192): 0 LP, ½ the notch at FREQ, 1 HP, the MODE
    /// pot's mix. Read on SEM only; inert on the others.
    pub morph: f32,
    /// FM3 IN and QM IN: the rows FM3's FREQ cell and QM's Q cell are
    /// (spec § 2). `filter_panel::repatch` moves them with their routes.
    jacks: JackPair,
}

/// Which synthesis engine is active.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum EngineType {
    #[default]
    Algo = 0,
    Modal = 1,
    /// The sample engine (ADR 0093): `dsp::tape_engine`.
    Tape = 2,
    /// The virtual analog: `dsp::va`.
    Va = 3,
    /// The drum machine (ADR 0265): `dsp::drum`.
    Drum = 4,
}

impl DiskCode for EngineType {
    fn disk_code(self) -> u8 {
        match self {
            EngineType::Algo => 0,
            EngineType::Modal => 1,
            EngineType::Tape => 2,
            EngineType::Va => 3,
            EngineType::Drum => 4,
        }
    }

    fn disk_ident(self) -> &'static str {
        match self {
            EngineType::Algo => "ALGO",
            EngineType::Modal => "MODAL",
            EngineType::Tape => "TAPE",
            EngineType::Va => "VA",
            EngineType::Drum => "DRUM",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        match c {
            0 => Some(EngineType::Algo),
            1 => Some(EngineType::Modal),
            2 => Some(EngineType::Tape),
            3 => Some(EngineType::Va),
            4 => Some(EngineType::Drum),
            _ => None,
        }
    }
}

impl EngineType {
    /// Every engine. Tests iterate this; see `engines_test.rs` for the
    /// exhaustive-match guard that makes a new variant a compile error there.
    pub const ALL: [EngineType; 5] = [
        EngineType::Algo,
        EngineType::Modal,
        EngineType::Tape,
        EngineType::Va,
        EngineType::Drum,
    ];

    /// The engines a player picks: the browser's INIT rows and NEW's INIT
    /// Sounds (TAPE since ADR 0187, DRUM since ADR 0265).
    pub const PLAYABLE: [EngineType; 5] = [
        EngineType::Algo,
        EngineType::Modal,
        EngineType::Va,
        EngineType::Tape,
        EngineType::Drum,
    ];

    /// The FX slot's reference: the engine's signal is multiplied by it
    /// into the slot and divided by it out (ADR 0155), so a pot bites the
    /// same on every engine and MIX 0 is the dry signal. A constant, never
    /// a running normaliser: the effect's dynamics survive. Measured as
    /// INIT's pre-filter peak at C4, velocity 100, over 100 blocks
    /// (`voice_fx_slot_test`):
    /// - ALGO 1.0: peak 1.000 (its carriers are normalised to unity).
    /// - MODAL 1/0.29: peak 0.349 at the strike, 0.219 held; 0.29, the
    ///   spike's STRING peak, sits between, the strike at 1.20 and the
    ///   held note at 0.76.
    /// - TAPE 1.0: it has no level of its own, so the measure is of a
    ///   full-scale source, which reads back at peak 1.000.
    /// - VA 1.0: peak 0.989, the reference the others are set to.
    /// - DRUM 1.0: its kernels are set near full scale (unmeasured until
    ///   its pads play, slice 1 Task 5).
    pub const fn fx_scale(self) -> f32 {
        match self {
            EngineType::Algo | EngineType::Tape | EngineType::Va | EngineType::Drum => 1.0,
            EngineType::Modal => 1.0 / 0.29,
        }
    }

    /// Short display label for the engine and its chain.
    pub fn label(self) -> &'static str {
        match self {
            EngineType::Algo => "Algo",
            EngineType::Modal => "Modal",
            EngineType::Tape => "Tape",
            EngineType::Va => "VA",
            EngineType::Drum => "Drum",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ParamSnapshot {
    /// Private: set only through `for_engine` (and so `Sound::init`) — one
    /// source of truth for engine choice (spec §6).
    engine: EngineType,
    pub filter: FilterParams,
    pub fx: crate::dsp::voice_fx::params::VoiceFxParams,
    pub envelopes: [EnvParams; 3],
    pub algo: crate::dsp::algo::params::AlgoParams,
    pub modal: crate::dsp::modal::ModalParams,
    pub tape: crate::dsp::tape_engine::TapeEngineParams,
    pub va: crate::dsp::va::VaParams,
    pub lfos: [crate::dsp::lfo::LfoParams; 3],
    pub out: OutParams,
    pub pitch: PitchParams,
    /// ALGO's OP 5 and OP 6 routes into the filter, VCA and FOLD (spec
    /// § 6): not a `Block`; stored as its own record.
    pub taps: crate::taps::TapRoutes,
}

impl ParamSnapshot {
    /// Whether this Sound moves `a` by its own motion, so the Part's knobs
    /// hand it on at once (ADR 0112): SCRUB's jog.
    pub fn moves_itself(&self, a: ParamAddr) -> bool {
        a.block == BlockRef::TapeEngine && crate::dsp::tape_engine::jogs(self.tape.machine, a.param)
    }

    /// Default params for `engine`.
    pub fn for_engine(engine: EngineType) -> Self {
        let mut p = Self {
            engine,
            ..Self::default()
        };
        let k = FilterKind::default_for(engine);
        p.filter.set_kind_raw(k);
        p.filter.set_mode(k.default_mode());
        p
    }

    pub fn engine(&self) -> EngineType {
        self.engine
    }
}

/// The one exhaustive dispatch from a block address to a Sound's values
/// (spec §2). UI and modulation go through this; DSP reads fields. The FX
/// and the mix settings belong to the Performance and Part, not the Sound.
impl BlockRead for ParamSnapshot {
    #[inline(never)]
    fn block(&self, b: BlockRef) -> Option<BlockView<'_>> {
        Some(BlockView::Plain(match b {
            BlockRef::Modal => &self.modal,
            BlockRef::TapeEngine => &self.tape,
            BlockRef::Va => &self.va,
            BlockRef::Algo => &self.algo,
            BlockRef::AlgoOp(op) => return Some(BlockView::Op(self.algo.op(op))),
            BlockRef::Filter => &self.filter,
            BlockRef::VoiceFx => &self.fx,
            BlockRef::Env(s) => &self.envelopes[s.index()],
            BlockRef::Lfo(s) => &self.lfos[s.index()],
            BlockRef::Out => &self.out,
            BlockRef::Pitch => &self.pitch,
            BlockRef::Chorus
            | BlockRef::Delay
            | BlockRef::Reverb
            | BlockRef::Tape
            | BlockRef::Comp
            | BlockRef::Part
            | BlockRef::PartMix(_)
            | BlockRef::Theme
            | BlockRef::Midi
            | BlockRef::OrbitChords
            | BlockRef::OrbitRing(_)
            | BlockRef::Tempo
            | BlockRef::Random
            | BlockRef::Pad
            | BlockRef::Kit
            | BlockRef::PadFilter
            | BlockRef::PadAmp
            | BlockRef::PadEnv
            | BlockRef::PadLfo
            | BlockRef::PadRoute(_) => return None,
        }))
    }
}

impl Blocks for ParamSnapshot {
    #[inline(never)]
    fn block_mut(&mut self, b: BlockRef) -> Option<BlockViewMut<'_>> {
        Some(BlockViewMut::Plain(match b {
            BlockRef::Modal => &mut self.modal,
            BlockRef::TapeEngine => &mut self.tape,
            BlockRef::Va => &mut self.va,
            BlockRef::Algo => &mut self.algo,
            BlockRef::AlgoOp(op) => return Some(BlockViewMut::Op(self.algo.op_mut(op))),
            BlockRef::Filter => &mut self.filter,
            BlockRef::VoiceFx => &mut self.fx,
            BlockRef::Env(s) => &mut self.envelopes[s.index()],
            BlockRef::Lfo(s) => &mut self.lfos[s.index()],
            BlockRef::Out => &mut self.out,
            BlockRef::Pitch => &mut self.pitch,
            BlockRef::Chorus
            | BlockRef::Delay
            | BlockRef::Reverb
            | BlockRef::Tape
            | BlockRef::Comp
            | BlockRef::Part
            | BlockRef::PartMix(_)
            | BlockRef::Theme
            | BlockRef::Midi
            | BlockRef::OrbitChords
            | BlockRef::OrbitRing(_)
            | BlockRef::Tempo
            | BlockRef::Random
            | BlockRef::Pad
            | BlockRef::Kit
            | BlockRef::PadFilter
            | BlockRef::PadAmp
            | BlockRef::PadEnv
            | BlockRef::PadLfo
            | BlockRef::PadRoute(_) => return None,
        }))
    }
}

impl Default for ParamSnapshot {
    fn default() -> Self {
        Self {
            engine: EngineType::default(),
            filter: FilterParams {
                cutoff: 20000.0, // fully open
                ..Default::default()
            },
            fx: crate::dsp::voice_fx::params::VoiceFxParams::default(),
            envelopes: [
                EnvParams::default(),
                EnvParams::default(),
                EnvParams {
                    env_type: EnvType::B,
                    ..EnvParams::default()
                },
            ],
            algo: crate::dsp::algo::params::AlgoParams::default(),
            modal: crate::dsp::modal::ModalParams::default(),
            tape: crate::dsp::tape_engine::TapeEngineParams::default(),
            va: crate::dsp::va::VaParams::default(),
            lfos: [crate::dsp::lfo::LfoParams::default(); 3],
            out: OutParams::default(),
            pitch: PitchParams::default(),
            taps: crate::taps::TapRoutes::default(),
        }
    }
}
