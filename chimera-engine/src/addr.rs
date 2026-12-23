// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Semantic parameter addresses (spec §2): an address names *what* a
//! parameter is, not where it sits on a page or in a chain, so rearranging
//! cells or reordering blocks never remaps a mod route.

use crate::block::{Block, ParamId, ParamSpec, find_spec};
use crate::dsp::algo::params::{OpView, OpViewMut};
use crate::dsp::modulator::{EnvSlot, LfoSlot};
use crate::orbit::RingIdx;

/// An operator of the Algo engine. `TryFrom<u8>` rejects values above 5, so an out-of-range
/// operator (bad sound or SysEx data) is unrepresentable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    A,
    B,
    C,
    D,
    E,
    F,
}

/// Rejected operator index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpOutOfRange(pub u8);

impl Op {
    pub const ALL: [Op; 6] = [Op::A, Op::B, Op::C, Op::D, Op::E, Op::F];

    /// Index into `AlgoParams::ops`.
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Step through the operators by encoder ticks, clamped at A and F.
    pub fn nudged(self, delta: i8) -> Op {
        Op::ALL[(self.index() as i16 + delta as i16).clamp(0, Op::ALL.len() as i16 - 1) as usize]
    }
}

impl TryFrom<u8> for Op {
    type Error = OpOutOfRange;

    fn try_from(v: u8) -> Result<Self, Self::Error> {
        Op::ALL.get(v as usize).copied().ok_or(OpOutOfRange(v))
    }
}

/// A PRISM tone, A to D (chimera#76).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    A,
    B,
    C,
    D,
}

impl Tone {
    pub const ALL: [Tone; 4] = [Tone::A, Tone::B, Tone::C, Tone::D];

    /// Its place in `ALL`.
    pub const fn index(self) -> usize {
        match self {
            Tone::A => 0,
            Tone::B => 1,
            Tone::C => 2,
            Tone::D => 3,
        }
    }

    /// Step through the tones by encoder ticks, held at A and D.
    pub fn nudged(self, delta: i8) -> Tone {
        let at = i16::try_from(self.index()).unwrap_or(0) + i16::from(delta);
        let at = usize::try_from(at.max(0)).unwrap_or(0);
        Tone::ALL.get(at).copied().unwrap_or(Tone::D)
    }

    /// Its place as the TONE knob draws it: A 0, D 1.
    pub const fn normalized(self) -> f32 {
        match self {
            Tone::A => 0.0,
            Tone::B => 1.0 / 3.0,
            Tone::C => 2.0 / 3.0,
            Tone::D => 1.0,
        }
    }

    /// The next tone, D wrapping to A (MIX + PLUS).
    pub const fn next(self) -> Tone {
        match self {
            Tone::A => Tone::B,
            Tone::B => Tone::C,
            Tone::C => Tone::D,
            Tone::D => Tone::A,
        }
    }

    /// The tone before, A wrapping to D (MIX + MINUS).
    pub const fn prev(self) -> Tone {
        match self {
            Tone::A => Tone::D,
            Tone::B => Tone::A,
            Tone::C => Tone::B,
            Tone::D => Tone::C,
        }
    }
}

/// One block instance of a Part voice. Multiple instances of one kind (two
/// filters) are sub-project 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockRef {
    Modal,
    /// TAPE's engine (`TapeEngineParams`). `Tape` is the master stage.
    TapeEngine,
    /// VA's engine (`VaParams`).
    Va,
    /// The Algo engine's voice-level parameters (`AlgoParams`).
    Algo,
    /// One Algo operator (`AlgoOpParams`).
    AlgoOp(Op),
    /// A PRISM tone's TONE block (`dsp::prism::params::ToneParams`).
    PrismTone(Tone),
    /// A PRISM tone's TMOD block: envelopes and LFOs (`ModParams`).
    PrismMod(Tone),
    Filter,
    /// The voice's FX slot (`VoiceFxParams`, ADR 0155).
    VoiceFx,
    /// ENV slot `n`: `envelopes[n]`.
    Env(crate::dsp::modulator::EnvSlot),
    /// LFO slot `n`: `lfos[n]`.
    Lfo(crate::dsp::modulator::LfoSlot),
    /// `OutParams { volume, pan }`
    Out,
    /// The voice's pitch (`PitchParams`), on every engine (ADR 0042).
    Pitch,
    /// Chorus, delay, reverb, tape and the master compressor: the Performance's shared FX.
    Chorus,
    Delay,
    Reverb,
    Tape,
    Comp,
    /// A Part's mix settings (`PartParams`): channel, mode, output, level,
    /// pan, SNAP, HELD.
    Part,
    /// SETTINGS › PERSONALIZE › THEME (`ThemeSettings`): held by the UI,
    /// not a Sound.
    Theme,
    /// SETTINGS › MIDI CONFIG (`MidiSettings`): SYNC, held by the UI and
    /// stored in SYSTEM (ADR 0080).
    Midi,
    /// Part n's `PartParams` from any page: the SETTINGS mirrors. UI-only,
    /// so not in `ALL` and never stored.
    PartMix(crate::project::PartId),
    /// ORBIT's chord ring (`ChordRing`): KEY, SCALE, BARS, SEGS. Project
    /// data, never a voice's.
    OrbitChords,
    /// ORBIT ring n of the live scene (`SceneRing`).
    OrbitRing(crate::orbit::RingIdx),
    /// ORBIT's BPM (`Bpm`): saved in its own record, so no block code and
    /// not in `ALL`.
    Tempo,
    /// SETTINGS › PART › RANDOMIZE (`Randomize`, ADR 0232): held by the UI,
    /// never stored, so not in `ALL`.
    Random,
    /// The Part's selected pad (`Pad`, ADR 0265): its kit's, stored in the
    /// kit record, so not in `ALL`.
    Pad,
    /// The Part's kit's own params (`Kit`: TONAL, ADR 0270), stored in the
    /// kit record, so not in `ALL`.
    Kit,
    /// The selected pad's FILTER, AMP, mod envelope, LFO and route `n`
    /// (`PadSound`, ADR 0269): the kit's, so not in `ALL`.
    PadFilter,
    PadAmp,
    PadEnv,
    PadLfo,
    PadRoute(crate::dsp::drum::sound::RouteId),
}

impl BlockRef {
    pub const ALL: [BlockRef; 42] = [
        BlockRef::Modal,
        BlockRef::Algo,
        BlockRef::AlgoOp(Op::A),
        BlockRef::AlgoOp(Op::B),
        BlockRef::AlgoOp(Op::C),
        BlockRef::AlgoOp(Op::D),
        BlockRef::AlgoOp(Op::E),
        BlockRef::AlgoOp(Op::F),
        BlockRef::Filter,
        BlockRef::Env(EnvSlot::Env1),
        BlockRef::Env(EnvSlot::Env2),
        BlockRef::Env(EnvSlot::Env3),
        BlockRef::Lfo(LfoSlot::Lfo1),
        BlockRef::Lfo(LfoSlot::Lfo2),
        BlockRef::Lfo(LfoSlot::Lfo3),
        BlockRef::Out,
        BlockRef::Pitch,
        BlockRef::Chorus,
        BlockRef::Delay,
        BlockRef::Reverb,
        BlockRef::Tape,
        BlockRef::Comp,
        BlockRef::Part,
        BlockRef::Theme,
        BlockRef::OrbitChords,
        BlockRef::OrbitRing(RingIdx::ALL[0]),
        BlockRef::OrbitRing(RingIdx::ALL[1]),
        BlockRef::OrbitRing(RingIdx::ALL[2]),
        BlockRef::OrbitRing(RingIdx::ALL[3]),
        BlockRef::OrbitRing(RingIdx::ALL[4]),
        BlockRef::Midi,
        BlockRef::TapeEngine,
        BlockRef::Va,
        BlockRef::VoiceFx,
        BlockRef::PrismTone(Tone::A),
        BlockRef::PrismTone(Tone::B),
        BlockRef::PrismTone(Tone::C),
        BlockRef::PrismTone(Tone::D),
        BlockRef::PrismMod(Tone::A),
        BlockRef::PrismMod(Tone::B),
        BlockRef::PrismMod(Tone::C),
        BlockRef::PrismMod(Tone::D),
    ];

    /// The block type's spec table (static; no instance needed).
    pub const fn specs(self) -> &'static [ParamSpec] {
        match self {
            BlockRef::Modal => &crate::dsp::modal::MODAL_SPECS,
            BlockRef::TapeEngine => &crate::dsp::tape_engine::TAPE_ENGINE_SPECS,
            BlockRef::Va => &crate::dsp::va::VA_SPECS,
            BlockRef::Algo => &crate::dsp::algo::params::ALGO_SPECS,
            BlockRef::AlgoOp(_) => &crate::dsp::algo::params::ALGO_OP_SPECS,
            BlockRef::PrismTone(_) => &crate::dsp::prism::params::PRISM_TONE_SPECS,
            BlockRef::PrismMod(_) => &crate::dsp::prism::params::PRISM_MOD_SPECS,
            BlockRef::Filter => &crate::params::FILTER_SPECS,
            BlockRef::VoiceFx => &crate::dsp::voice_fx::params::VOICE_FX_SPECS,
            BlockRef::Env(_) => &crate::params::ENV_SPECS,
            BlockRef::Lfo(_) => &crate::dsp::lfo::LFO_SPECS,
            BlockRef::Out => &crate::params::OUT_SPECS,
            BlockRef::Pitch => &crate::params::PITCH_SPECS,
            BlockRef::Chorus => &crate::dsp::chorus::CHORUS_SPECS,
            BlockRef::Delay => &crate::dsp::delay::DELAY_SPECS,
            BlockRef::Reverb => &crate::dsp::reverb::REVERB_SPECS,
            BlockRef::Tape => &crate::dsp::tape::TAPE_SPECS,
            BlockRef::Comp => &crate::dsp::comp::COMP_SPECS,
            BlockRef::Part | BlockRef::PartMix(_) => &crate::part::PART_SPECS,
            BlockRef::Theme => &crate::theme_settings::THEME_SPECS,
            BlockRef::Midi => &crate::midi_settings::MIDI_SPECS,
            BlockRef::OrbitChords => &crate::orbit::scene::CHORD_SPECS,
            BlockRef::OrbitRing(_) => &crate::orbit::scene::RING_SPECS,
            BlockRef::Tempo => &crate::orbit::scene::TEMPO_SPECS,
            BlockRef::Random => &crate::randomize::RANDOM_SPECS,
            BlockRef::Pad => &crate::dsp::drum::params::PAD_SPECS,
            BlockRef::Kit => &crate::dsp::drum::params::KIT_SPECS,
            // The Sound filter's own table: a pad holds only `PadFilter::IDS`,
            // the only ids its `Block::spec`, `get` and `write` admit.
            BlockRef::PadFilter => &crate::params::FILTER_SPECS,
            BlockRef::PadAmp => &crate::dsp::drum::params::PAD_AMP_SPECS,
            BlockRef::PadEnv => &crate::dsp::drum::params::PAD_ENV_SPECS,
            BlockRef::PadLfo => &crate::dsp::drum::params::PAD_LFO_SPECS,
            BlockRef::PadRoute(_) => &crate::dsp::drum::params::PAD_ROUTE_SPECS,
        }
    }

    /// The selected pad's: its own params or its sound's (ADR 0265, 0269).
    /// One of a PRISM tone's two blocks.
    pub const fn is_tone(self) -> bool {
        matches!(self, BlockRef::PrismTone(_) | BlockRef::PrismMod(_))
    }

    pub const fn is_pad(self) -> bool {
        matches!(
            self,
            BlockRef::Pad
                | BlockRef::PadFilter
                | BlockRef::PadAmp
                | BlockRef::PadEnv
                | BlockRef::PadLfo
                | BlockRef::PadRoute(_)
        )
    }

    /// A Sound holds it (`ParamSnapshot`'s blocks): what a Part's knobs
    /// glide (ADR 0112). `ParamSnapshot`'s dispatch agrees (a test).
    pub const fn in_sound(self) -> bool {
        match self {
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
            | BlockRef::Pitch => true,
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
            | BlockRef::PadRoute(_) => false,
        }
    }

    /// Whether `Voice::render` reads this block from its modulated copy and
    /// hears it without a route of its own. ENV slots read their LEVEL, TIME,
    /// RISE, FALL and SHAPE sums per block, LFO slots their DEPTH's, a block
    /// late; FX run outside `Voice`.
    pub const fn voice_reads(self) -> bool {
        match self {
            BlockRef::Modal
            | BlockRef::Va
            | BlockRef::Algo
            | BlockRef::AlgoOp(_)
            | BlockRef::Filter
            | BlockRef::Out
            | BlockRef::Pitch
            | BlockRef::VoiceFx
            | BlockRef::TapeEngine
            | BlockRef::Env(_)
            | BlockRef::Lfo(_) => true,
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
            | BlockRef::PadRoute(_)
            // A single tone is no destination: the matrix reaches a PRISM
            // Sound's whole-Sound targets and ALL only (PRISM spec).
            | BlockRef::PrismTone(_)
            | BlockRef::PrismMod(_) => false,
        }
    }
}

/// The Part's knobs are a Sound's (ADR 0112): no other block declares one,
/// so none is left unglided by a knob that never sees it.
const _: () = {
    const fn knobs_in(specs: &[ParamSpec]) -> bool {
        let mut index = 0;
        while index < specs.len() {
            if specs[index].motion().knob().is_some() {
                return true;
            }
            index += 1;
        }
        false
    }
    let mut index = 0;
    while index < BlockRef::ALL.len() {
        let block = BlockRef::ALL[index];
        assert!(block.in_sound() || !knobs_in(block.specs()));
        index += 1;
    }
    assert!(!knobs_in(BlockRef::Tempo.specs()));
};

/// A parameter of a block instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParamAddr {
    pub block: BlockRef,
    pub param: ParamId,
}

impl ParamAddr {
    pub const fn new(block: BlockRef, param: ParamId) -> Self {
        Self { block, param }
    }

    pub const fn spec(self) -> Option<&'static ParamSpec> {
        find_spec(self.block.specs(), self.param)
    }

    /// Modulation may target this address: the spec says the value is read
    /// per block *and* `Voice` reads this block instance (plan D7).
    // Inlined: bank 2's `ed` calls it too, so no out-of-line copy
    // stays in bank 1 for it (ADR 0289).
    #[inline(always)]
    pub const fn modulatable(self) -> bool {
        self.block.voice_reads()
            && match self.spec() {
                Some(s) => s.modulatable,
                None => false,
            }
    }
}

/// A block as `BlockRead::block` lends it: an operator through its
/// guard (`OpView`), so WAVE reads its kind; any other block as itself.
pub enum BlockView<'a> {
    Plain(&'a dyn Block),
    Op(OpView<'a>),
}

/// `BlockView`, writable: an operator's WAVE writes go through the formant
/// budget (`OpViewMut`).
pub enum BlockViewMut<'a> {
    Plain(&'a mut dyn Block),
    Op(OpViewMut<'a>),
}

impl<'a> core::ops::Deref for BlockView<'a> {
    type Target = dyn Block + 'a;

    #[inline]
    fn deref(&self) -> &Self::Target {
        match self {
            BlockView::Plain(block) => *block,
            BlockView::Op(op) => op,
        }
    }
}

impl<'a> core::ops::Deref for BlockViewMut<'a> {
    type Target = dyn Block + 'a;

    #[inline]
    fn deref(&self) -> &Self::Target {
        match self {
            BlockViewMut::Plain(b) => &**b,
            BlockViewMut::Op(o) => o,
        }
    }
}

impl core::ops::DerefMut for BlockViewMut<'_> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            BlockViewMut::Plain(b) => &mut **b,
            BlockViewMut::Op(o) => o,
        }
    }
}

/// The read half of `Blocks`, for code that only reads: a page's values, a
/// frame. A `BlockRead` alone can't be written through.
pub trait BlockRead {
    fn block(&self, b: BlockRef) -> Option<BlockView<'_>>;
}

/// Resolves block addresses to values (spec § Data model). A Sound's
/// `ParamSnapshot` holds the voice blocks; a Part view (`PartEdit`) adds the
/// shared FX. `None`: the address is not held here.
pub trait Blocks: BlockRead {
    fn block_mut(&mut self, b: BlockRef) -> Option<BlockViewMut<'_>>;
}
