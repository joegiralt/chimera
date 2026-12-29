// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::addr::{BlockRead, BlockRef, BlockView, BlockViewMut, Blocks, ParamAddr};
use crate::block::DiskCode;
use crate::dsp::algo::params::AlgoParams;
use crate::dsp::filter::{FilterKind, FilterMode, K2040Voice};
use crate::dsp::modal::ModalParams;
use crate::dsp::modulator::EnvType;
use crate::dsp::prism::params::PrismParams;
use crate::dsp::tape_engine::TapeEngineParams;
use crate::dsp::va::VaParams;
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
    /// Up to four layered tones (chimera#76): `dsp::prism`.
    Prism = 5,
}

impl DiskCode for EngineType {
    fn disk_code(self) -> u8 {
        match self {
            EngineType::Algo => 0,
            EngineType::Modal => 1,
            EngineType::Tape => 2,
            EngineType::Va => 3,
            EngineType::Drum => 4,
            EngineType::Prism => 5,
        }
    }

    fn disk_ident(self) -> &'static str {
        match self {
            EngineType::Algo => "ALGO",
            EngineType::Modal => "MODAL",
            EngineType::Tape => "TAPE",
            EngineType::Va => "VA",
            EngineType::Drum => "DRUM",
            EngineType::Prism => "PRISM",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        match c {
            0 => Some(EngineType::Algo),
            1 => Some(EngineType::Modal),
            2 => Some(EngineType::Tape),
            3 => Some(EngineType::Va),
            4 => Some(EngineType::Drum),
            5 => Some(EngineType::Prism),
            _ => None,
        }
    }
}

impl EngineType {
    /// Every engine. Tests iterate this; see `engines_test.rs` for the
    /// exhaustive-match guard that makes a new variant a compile error there.
    pub const ALL: [EngineType; 6] = [
        EngineType::Algo,
        EngineType::Modal,
        EngineType::Tape,
        EngineType::Va,
        EngineType::Drum,
        EngineType::Prism,
    ];

    /// The engines a player picks: the browser's INIT rows and NEW's INIT
    /// Sounds (TAPE since ADR 0187, DRUM since ADR 0265, PRISM since its
    /// engine sounds, PRISM plan Task 6).
    pub const PLAYABLE: [EngineType; 6] = [
        EngineType::Algo,
        EngineType::Modal,
        EngineType::Va,
        EngineType::Tape,
        EngineType::Drum,
        EngineType::Prism,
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
    /// - PRISM 1/1.24: peak 1.241, INIT's SAW at full LEVEL through half
    ///   its VEL (0.89 at 100) and the tones' L+R at the kernel's mix
    ///   gain (1.56 for a centred tone).
    pub const fn fx_scale(self) -> f32 {
        match self {
            EngineType::Algo | EngineType::Tape | EngineType::Va | EngineType::Drum => 1.0,
            EngineType::Modal => 1.0 / 0.29,
            EngineType::Prism => 1.0 / 1.24,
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
            EngineType::Prism => "Prism",
        }
    }
}

/// One engine's settings: a Sound plays one engine, so the engines share
/// their bytes (ADR 0413). DRUM's live in its kit.
#[derive(Clone, Copy, Debug)]
pub enum EngineParams {
    Algo(AlgoParams),
    Modal(ModalParams),
    Tape(TapeEngineParams),
    Va(VaParams),
    Drum,
    Prism(PrismParams),
}

impl EngineParams {
    /// `engine`'s defaults.
    pub const fn of(engine: EngineType) -> Self {
        match engine {
            EngineType::Algo => Self::Algo(AlgoParams::DEFAULT),
            EngineType::Modal => Self::Modal(ModalParams::DEFAULT),
            EngineType::Tape => Self::Tape(TapeEngineParams::DEFAULT),
            EngineType::Va => Self::Va(VaParams::DEFAULT),
            EngineType::Drum => Self::Drum,
            EngineType::Prism => Self::Prism(PrismParams::DEFAULT),
        }
    }

    pub const fn engine(&self) -> EngineType {
        match self {
            Self::Algo(_) => EngineType::Algo,
            Self::Modal(_) => EngineType::Modal,
            Self::Tape(_) => EngineType::Tape,
            Self::Va(_) => EngineType::Va,
            Self::Drum => EngineType::Drum,
            Self::Prism(_) => EngineType::Prism,
        }
    }
}

/// What another engine's Sound reads for these settings (ADR 0413).
pub(crate) static NEUTRAL_ALGO: AlgoParams = AlgoParams::DEFAULT;
static NEUTRAL_MODAL: ModalParams = ModalParams::DEFAULT;
static NEUTRAL_TAPE: TapeEngineParams = TapeEngineParams::DEFAULT;
static NEUTRAL_VA: VaParams = VaParams::DEFAULT;
static NEUTRAL_PRISM: PrismParams = PrismParams::DEFAULT;

/// The ALGO operators another engine's Sound writes INIT's RR record for
/// (ADR 0063, 0413): each from `for_engine`, none from the neutral, those
/// a decode reads. Its file re-encodes byte for byte; an ALGO Sound's own
/// RR lives in its settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LegacyRr(u8);

impl LegacyRr {
    pub(crate) const ALL: Self = Self(0b11_1111);
    pub(crate) const NONE: Self = Self(0);

    pub(crate) fn has(self, op: crate::addr::Op) -> bool {
        self.0 & (1 << op.index()) != 0
    }

    pub(crate) fn insert(&mut self, op: crate::addr::Op) {
        self.0 |= 1 << op.index();
    }
}

#[derive(Clone)]
pub struct ParamSnapshot {
    /// Private: the engine and its settings, set only through `for_engine`
    /// (and so `Sound::init`): one source of truth for engine choice (spec
    /// §6). Another engine's settings read neutral and refuse writes.
    engine_params: EngineParams,
    pub(crate) legacy_rr: LegacyRr,
    pub filter: FilterParams,
    pub fx: crate::dsp::voice_fx::params::VoiceFxParams,
    pub envelopes: [EnvParams; 3],
    pub lfos: [crate::dsp::lfo::LfoParams; 3],
    pub out: OutParams,
    pub pitch: PitchParams,
    /// ALGO's OP 5 and OP 6 routes into the filter, VCA and FOLD (spec
    /// § 6): not a `Block`; stored as its own record.
    pub taps: crate::taps::TapRoutes,
}

/// The printed form `neutral_v1.txt` pins (ADR 0087): every engine's
/// settings as they read, in the order the fields once had.
impl core::fmt::Debug for ParamSnapshot {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ParamSnapshot")
            .field("engine", &self.engine())
            .field("filter", &self.filter)
            .field("fx", &self.fx)
            .field("envelopes", &self.envelopes)
            .field("algo", self.algo())
            .field("modal", self.modal())
            .field("tape", self.tape())
            .field("va", self.va())
            .field("lfos", &self.lfos)
            .field("out", &self.out)
            .field("pitch", &self.pitch)
            .field("taps", &self.taps)
            .finish()
    }
}

impl ParamSnapshot {
    /// Whether this Sound moves `a` by its own motion, so the Part's knobs
    /// hand it on at once (ADR 0112): SCRUB's jog.
    pub fn moves_itself(&self, a: ParamAddr) -> bool {
        a.block == BlockRef::TapeEngine
            && crate::dsp::tape_engine::jogs(self.tape().machine, a.param)
    }

    /// Default params for `engine`.
    pub fn for_engine(engine: EngineType) -> Self {
        let mut p = Self {
            engine_params: EngineParams::of(engine),
            ..Self::default()
        };
        let k = FilterKind::default_for(engine);
        p.filter.set_kind_raw(k);
        p.filter.set_mode(k.default_mode());
        p
    }

    pub fn engine(&self) -> EngineType {
        self.engine_params.engine()
    }

    pub fn engine_params(&self) -> &EngineParams {
        &self.engine_params
    }

    /// ALGO's settings; another engine's Sound reads the defaults.
    #[inline(never)]
    pub fn algo(&self) -> &AlgoParams {
        match &self.engine_params {
            EngineParams::Algo(algo) => algo,
            EngineParams::Modal(_)
            | EngineParams::Tape(_)
            | EngineParams::Va(_)
            | EngineParams::Drum
            | EngineParams::Prism(_) => &NEUTRAL_ALGO,
        }
    }

    /// ALGO's settings to write; `None` on another engine's Sound.
    pub fn algo_mut(&mut self) -> Option<&mut AlgoParams> {
        match &mut self.engine_params {
            EngineParams::Algo(algo) => Some(algo),
            EngineParams::Modal(_)
            | EngineParams::Tape(_)
            | EngineParams::Va(_)
            | EngineParams::Drum
            | EngineParams::Prism(_) => None,
        }
    }

    /// MODAL's settings; another engine's Sound reads the defaults.
    #[inline(never)]
    pub fn modal(&self) -> &ModalParams {
        match &self.engine_params {
            EngineParams::Modal(modal) => modal,
            EngineParams::Algo(_)
            | EngineParams::Tape(_)
            | EngineParams::Va(_)
            | EngineParams::Drum
            | EngineParams::Prism(_) => &NEUTRAL_MODAL,
        }
    }

    /// MODAL's settings to write; `None` on another engine's Sound.
    pub fn modal_mut(&mut self) -> Option<&mut ModalParams> {
        match &mut self.engine_params {
            EngineParams::Modal(modal) => Some(modal),
            EngineParams::Algo(_)
            | EngineParams::Tape(_)
            | EngineParams::Va(_)
            | EngineParams::Drum
            | EngineParams::Prism(_) => None,
        }
    }

    /// TAPE's settings; another engine's Sound reads the defaults.
    #[inline(never)]
    pub fn tape(&self) -> &TapeEngineParams {
        match &self.engine_params {
            EngineParams::Tape(tape) => tape,
            EngineParams::Algo(_)
            | EngineParams::Modal(_)
            | EngineParams::Va(_)
            | EngineParams::Drum
            | EngineParams::Prism(_) => &NEUTRAL_TAPE,
        }
    }

    /// TAPE's settings to write; `None` on another engine's Sound.
    pub fn tape_mut(&mut self) -> Option<&mut TapeEngineParams> {
        match &mut self.engine_params {
            EngineParams::Tape(tape) => Some(tape),
            EngineParams::Algo(_)
            | EngineParams::Modal(_)
            | EngineParams::Va(_)
            | EngineParams::Drum
            | EngineParams::Prism(_) => None,
        }
    }

    /// VA's settings; another engine's Sound reads the defaults.
    #[inline(never)]
    pub fn va(&self) -> &VaParams {
        match &self.engine_params {
            EngineParams::Va(va) => va,
            EngineParams::Algo(_)
            | EngineParams::Modal(_)
            | EngineParams::Tape(_)
            | EngineParams::Drum
            | EngineParams::Prism(_) => &NEUTRAL_VA,
        }
    }

    /// VA's settings to write; `None` on another engine's Sound.
    pub fn va_mut(&mut self) -> Option<&mut VaParams> {
        match &mut self.engine_params {
            EngineParams::Va(va) => Some(va),
            EngineParams::Algo(_)
            | EngineParams::Modal(_)
            | EngineParams::Tape(_)
            | EngineParams::Drum
            | EngineParams::Prism(_) => None,
        }
    }

    /// PRISM's settings; another engine's Sound reads the defaults.
    #[inline(never)]
    pub fn prism(&self) -> &PrismParams {
        match &self.engine_params {
            EngineParams::Prism(prism) => prism,
            EngineParams::Algo(_)
            | EngineParams::Modal(_)
            | EngineParams::Tape(_)
            | EngineParams::Va(_)
            | EngineParams::Drum => &NEUTRAL_PRISM,
        }
    }

    /// PRISM's settings to write; `None` on another engine's Sound.
    pub fn prism_mut(&mut self) -> Option<&mut PrismParams> {
        match &mut self.engine_params {
            EngineParams::Prism(prism) => Some(prism),
            EngineParams::Algo(_)
            | EngineParams::Modal(_)
            | EngineParams::Tape(_)
            | EngineParams::Va(_)
            | EngineParams::Drum => None,
        }
    }
}

/// The one exhaustive dispatch from a block address to a Sound's values
/// (spec §2). UI and modulation go through this; DSP reads fields. The FX
/// and the mix settings belong to the Performance and Part, not the Sound.
/// Another engine's blocks are not this Sound's: `None` (ADR 0413).
impl BlockRead for ParamSnapshot {
    #[inline(never)]
    fn block(&self, b: BlockRef) -> Option<BlockView<'_>> {
        Some(BlockView::Plain(match (b, &self.engine_params) {
            (BlockRef::Modal, EngineParams::Modal(modal)) => modal,
            (BlockRef::TapeEngine, EngineParams::Tape(tape)) => tape,
            (BlockRef::Va, EngineParams::Va(va)) => va,
            (BlockRef::Algo, EngineParams::Algo(algo)) => algo,
            (BlockRef::AlgoOp(op), EngineParams::Algo(algo)) => {
                return Some(BlockView::Op(algo.op(op)));
            }
            (BlockRef::PrismTone(tone), EngineParams::Prism(prism)) => prism.tone(tone),
            (BlockRef::PrismMod(tone), EngineParams::Prism(prism)) => prism.mods(tone),
            (BlockRef::Filter, _) => &self.filter,
            (BlockRef::VoiceFx, _) => &self.fx,
            (BlockRef::Env(slot), _) => &self.envelopes[slot.index()],
            (BlockRef::Lfo(slot), _) => &self.lfos[slot.index()],
            (BlockRef::Out, _) => &self.out,
            (BlockRef::Pitch, _) => &self.pitch,
            // Another engine's settings, or not a Sound's block.
            (
                BlockRef::Modal
                | BlockRef::TapeEngine
                | BlockRef::Va
                | BlockRef::Algo
                | BlockRef::AlgoOp(_)
                | BlockRef::PrismTone(_)
                | BlockRef::PrismMod(_)
                | BlockRef::Chorus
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
                | BlockRef::PadRoute(_),
                _,
            ) => return None,
        }))
    }
}

impl Blocks for ParamSnapshot {
    #[inline(never)]
    fn block_mut(&mut self, b: BlockRef) -> Option<BlockViewMut<'_>> {
        Some(BlockViewMut::Plain(match (b, &mut self.engine_params) {
            (BlockRef::Modal, EngineParams::Modal(modal)) => modal,
            (BlockRef::TapeEngine, EngineParams::Tape(tape)) => tape,
            (BlockRef::Va, EngineParams::Va(va)) => va,
            (BlockRef::Algo, EngineParams::Algo(algo)) => algo,
            (BlockRef::AlgoOp(op), EngineParams::Algo(algo)) => {
                return Some(BlockViewMut::Op(algo.op_mut(op)));
            }
            (BlockRef::PrismTone(tone), EngineParams::Prism(prism)) => prism.tone_mut(tone),
            (BlockRef::PrismMod(tone), EngineParams::Prism(prism)) => prism.mods_mut(tone),
            (BlockRef::Filter, _) => &mut self.filter,
            (BlockRef::VoiceFx, _) => &mut self.fx,
            (BlockRef::Env(slot), _) => &mut self.envelopes[slot.index()],
            (BlockRef::Lfo(slot), _) => &mut self.lfos[slot.index()],
            (BlockRef::Out, _) => &mut self.out,
            (BlockRef::Pitch, _) => &mut self.pitch,
            // Another engine's settings, or not a Sound's block.
            (
                BlockRef::Modal
                | BlockRef::TapeEngine
                | BlockRef::Va
                | BlockRef::Algo
                | BlockRef::AlgoOp(_)
                | BlockRef::PrismTone(_)
                | BlockRef::PrismMod(_)
                | BlockRef::Chorus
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
                | BlockRef::PadRoute(_),
                _,
            ) => return None,
        }))
    }
}

impl Default for ParamSnapshot {
    fn default() -> Self {
        Self {
            engine_params: EngineParams::of(EngineType::default()),
            legacy_rr: LegacyRr::ALL,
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
            lfos: [crate::dsp::lfo::LfoParams::default(); 3],
            out: OutParams::default(),
            pitch: PitchParams::default(),
            taps: crate::taps::TapRoutes::default(),
        }
    }
}
