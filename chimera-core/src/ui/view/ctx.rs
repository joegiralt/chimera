// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::T;
use super::source::SourceState;
use crate::addr::{BlockRead, BlockRef, Op};
use crate::dsp::algo::kinds::OpKind;
use crate::dsp::algo::params::AlgoOpParams;
use crate::dsp::algo::plan::OPS;
use crate::dsp::chorus::{ChorusMode, ChorusParams};
use crate::dsp::delay::{DelayParams, DelaySync, DelayType};
use crate::dsp::drum::params::PadParams;
use crate::dsp::drum::sound::{PadSound, RouteId};
use crate::dsp::drum::types::{Kit, PadId, PadMachine, Tonal};
use crate::dsp::filter::FilterKind;
use crate::dsp::lfo::LfoParams;
use crate::dsp::modal::{ModalParams, ResonatorMode};
use crate::dsp::modulator::{
    EnvForm, EnvSlot, EnvSpeed, EnvType, Func, FuncMode, LfoForm, LfoSlot, LfoType, pick,
};
use crate::dsp::reverb::{ReverbParams, ReverbType, in_plate_zone};
use crate::dsp::tape_engine::{Choice, Direction, MachineIndex, TapeMachine, Tron};
use crate::dsp::voice_fx::params::{FxType, VoiceFxParams};
use crate::orbit::RingIdx;
use crate::orbit::clock::ClockSource;
use crate::params::{EnvParams, FilterParams};
use crate::ui::hint::Hint;
use crate::ui::reverb_panel;
use crate::ui::theme_settings::Pages;

/// What an ENV slot's page resolves against: type A's panel follows its
/// SPEED, type B's its MODE and that MODE's FORM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvKind {
    A(EnvSpeed),
    B(Func),
}

/// What an LFO slot's page resolves against: CLASSIC, or FUNC and its
/// FORM (FUNC's MODE is always LFO).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfoKind {
    Classic,
    Func(LfoForm),
}

/// B's `Func` from its MODE and FORM values (FORM indexes MODE's list).
fn func_at(mode: f32, form: f32) -> Func {
    match pick(&FuncMode::ALL, mode) {
        FuncMode::Env => Func::Env(pick(&EnvForm::ALL, form)),
        FuncMode::Lfo => Func::Lfo(pick(&LfoForm::ALL, form)),
        FuncMode::Burst => Func::Burst(pick(&EnvForm::ALL, form)),
    }
}

/// What a page's panels resolve against (spec § UI "Slot binding").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotCtx {
    pub sel_op: Op,
    pub kind: FilterKind,
    /// The FX TYPE: which pots FLT › FX shows.
    pub fx: FxType,
    pub envs: [EnvKind; 3],
    pub lfos: [LfoKind; 3],
    /// MODEL: which cells MDL2 shows.
    pub model: ResonatorMode,
    /// TAPE's machine: its labels and cells.
    pub tape: TapeMachine,
    /// WALK once through (FORWARD or REVERSE), and TRON then: off, FADE
    /// ends in HOLD; on, LENGTH reads the tape's seconds. `None` around a
    /// loop, or off WALK.
    pub once: Option<Tron>,
    /// TAPE's PERIOD is 0: an unpitched source plays MONO as POLY.
    pub unpitched: bool,
    /// SCRUB's KEY is POSITION: FINGER's hint says a key places it.
    pub keys_place: bool,
    /// TAPE's SOURCE as SRC reads it.
    pub src: SourceState,
    /// SOURCE's hint when the streamed source's RAM heads are another
    /// Part's (private #599, `notes::heads_hint`).
    pub heads: Option<Hint>,
    /// The chorus MODE the CHORUS send hints.
    pub chorus: ChorusMode,
    /// The reverb panel REV and REV › MORE show (`reverb_panel::shown`).
    pub rev: ReverbType,
    /// The delay's TYPE: the other TYPE's cells dim (`delay_note`).
    pub delay: DelayType,
    /// The delay's SYNC: under it the TIME cell is the note (ADR 0302).
    pub delay_sync: DelaySync,
    /// HALL's SIZE sits in its plate zone: the SIZE cell reads `PLATE`.
    pub plate: bool,
    /// The ORBIT ring the location selects: what `SelectedRing` edits.
    pub ring: RingIdx,
    /// ORBIT's clock: BPM is inert while MIDI leads.
    pub clock: ClockSource,
    /// Each operator's kind: which cells its OP page shows.
    pub op_kinds: [OpKind; OPS],
    /// THEME's PAGES: which key a hint names for the next sub-page.
    pub pages: Pages,
    /// Who takes each MIDI CONFIG › CONTROL channel that loses it, two bits
    /// each (`control::clashes`, ADR 0254): their cells dim.
    pub clash: u16,
    /// The selected pad's machine: which knob cells it shows. `None`
    /// where the `BlockRead` holds no pad (a Sound's params): every knob
    /// cell is then empty, as on a NONE pad, whose other cells dim (ADR
    /// 0318).
    pub pad: Option<PadMachine>,
    /// The Part's selected pad: what PAD shows and the header names.
    /// `SlotCtx::read` can't see it and takes pad 1; `UiState::ctx` sets
    /// it.
    pub sel_pad: PadId,
    /// The machine of the kit's TONAL pad; `None` with TONAL OFF, and
    /// where `SlotCtx::read` sees no kit.
    pub tonal: Option<PadMachine>,
    /// The selected pad's filter KIND: which panel its FLT cells show.
    pub pad_kind: FilterKind,
    /// The selected pad's route the route cells edit: the UI's
    /// (`UiState::ctx`), route 1 elsewhere.
    pub route: RouteId,
    /// A DRUM Part's pages: `kind` is the pad's, and FLT › MOD's SEM
    /// OUTPUT the pad's MODE.
    pub drum: bool,
    /// PRISM's tone pages: the tone `SelectedTone` edits. The UI's
    /// (`UiState::ctx`), tone A elsewhere.
    pub prism: crate::ui::prism::PrismView,
}

impl SlotCtx {
    /// Read from any `BlockRead`: a Sound's params or a Part view.
    pub fn read(params: &impl BlockRead, sel_op: Op) -> Self {
        let get = |b: BlockRef, id| params.block(b).map_or(0.0, |blk| blk.get(id));
        let rev = ReverbParams {
            kind: ReverbType::at(get(BlockRef::Reverb, ReverbParams::TYPE)),
            size: get(BlockRef::Reverb, ReverbParams::SIZE),
            ..ReverbParams::default()
        };
        let tape = TapeMachine::from_index(MachineIndex(get(BlockRef::TapeEngine, T::MODEL) as u8));
        Self {
            sel_op,
            chorus: ChorusMode::from_u8(get(BlockRef::Chorus, ChorusParams::MODE) as u8),
            kind: FilterKind::from_index(get(BlockRef::Filter, FilterParams::KIND)),
            fx: FxType::from_index(get(BlockRef::VoiceFx, VoiceFxParams::TYPE)),
            envs: EnvSlot::ALL.map(|s| {
                let at = |id| get(BlockRef::Env(s), id);
                match pick(&EnvType::ALL, at(EnvParams::TYPE)) {
                    EnvType::A => EnvKind::A(pick(&EnvSpeed::ALL, at(EnvParams::SPEED))),
                    EnvType::B => EnvKind::B(func_at(at(EnvParams::MODE), at(EnvParams::FORM))),
                }
            }),
            lfos: LfoSlot::ALL.map(|s| {
                let at = |id| get(BlockRef::Lfo(s), id);
                match pick(&LfoType::ALL, at(LfoParams::TYPE)) {
                    LfoType::Classic => LfoKind::Classic,
                    LfoType::Func => LfoKind::Func(pick(&LfoForm::ALL, at(LfoParams::FORM))),
                }
            }),
            model: ResonatorMode::from_u8(get(BlockRef::Modal, ModalParams::MODE) as u8),
            tape,
            once: (tape == TapeMachine::Walk
                && Direction::from_value(get(BlockRef::TapeEngine, T::MODE))
                    .is_some_and(Direction::once))
            .then(|| Tron::from_value(get(BlockRef::TapeEngine, T::TRON)).unwrap_or(Tron::Off)),
            unpitched: get(BlockRef::TapeEngine, T::PERIOD) == 0.0,
            keys_place: get(BlockRef::TapeEngine, T::KEY) == 0.0,
            src: SourceState::None,
            heads: None,
            rev: reverb_panel::shown(rev.kind),
            // The project's, not a Sound's: `UiState::ctx` sets it.
            delay: DelayType::Tape,
            delay_sync: DelaySync::Free,
            plate: in_plate_zone(&rev),
            ring: RingIdx::ALL[0],
            clock: ClockSource::Internal,
            op_kinds: Op::ALL
                .map(|op| OpKind::clamped(get(BlockRef::AlgoOp(op), AlgoOpParams::WAVE) as u8)),
            pages: crate::ui::theme_settings::ThemeSettings::DEFAULT.pages,
            clash: 0,
            pad: params
                .block(BlockRef::Pad)
                .and_then(|b| PadMachine::from_index(b.get(PadParams::MACHINE) as usize)),
            sel_pad: PadId::ALL[0],
            tonal: None,
            pad_kind: params
                .block(BlockRef::PadFilter)
                .map_or(PadSound::DEFAULT.filter().kind(), |b| {
                    FilterKind::from_index(b.get(FilterParams::KIND))
                }),
            route: RouteId::ALL[0],
            drum: false,
            prism: crate::ui::prism::PrismView::NEW,
        }
    }

    /// This context on `kit` with pad `id` selected: its machine, and the
    /// TONAL pad's. Inlined into each caller, `UiState::ctx` and bank 2's
    /// `ed` (ADR 0285), so bank 1 holds no second copy.
    #[inline(always)]
    pub fn on_kit(self, kit: &Kit, id: PadId) -> Self {
        Self {
            pad: Some(kit.pad(id).machine()),
            sel_pad: id,
            tonal: match kit.tonal() {
                Tonal::Off => None,
                Tonal::Pad(p) => Some(kit.pad(p).machine()),
            },
            pad_kind: kit.pad(id).sound().filter().kind(),
            ..self
        }
    }

    /// This context on a DRUM Part: FLT shows the selected pad's KIND.
    /// Inlined as `on_kit` is.
    #[inline(always)]
    pub fn on_drum(self) -> Self {
        Self {
            drum: true,
            kind: self.pad_kind,
            ..self
        }
    }

    /// This context with the pad's route `route` selected.
    pub fn on_route(self, route: RouteId) -> Self {
        Self { route, ..self }
    }

    /// This context under THEME's PAGES.
    pub fn on_pages(self, pages: Pages) -> Self {
        Self { pages, ..self }
    }

    /// This context with SOURCE read as `src`.
    pub fn on_source(self, src: SourceState) -> Self {
        Self { src, ..self }
    }

    /// The models a page's name follows.
    pub fn models(&self) -> Models {
        Models {
            modal: self.model,
            tape: self.tape,
            pad: self.pad.map(|m| (self.sel_pad, m)),
        }
    }

    /// This context on ORBIT ring `ring`.
    pub fn on_ring(self, ring: RingIdx) -> Self {
        Self { ring, ..self }
    }

    /// This context under reverb `rev` (its TYPE's shown panel, and HALL's
    /// plate zone): a Sound's params hold no FX.
    pub fn on_rev(self, rev: &ReverbParams) -> Self {
        Self {
            rev: reverb_panel::shown(rev.kind),
            plate: in_plate_zone(rev),
            ..self
        }
    }

    /// This context under the project delay `fx` (a Sound's params hold
    /// no FX): which TYPE's cells dim, and what TIME turns.
    pub fn on_delay(self, fx: &DelayParams) -> Self {
        Self {
            delay: fx.kind(),
            delay_sync: fx.played_sync(),
            ..self
        }
    }

    /// This context under the project chorus `fx` (a Sound's params hold
    /// no FX): the mode the CHORUS send hints.
    pub fn on_chorus(self, fx: &ChorusParams) -> Self {
        Self {
            chorus: ChorusMode::from_u8(fx.mode),
            ..self
        }
    }

    /// This context under ORBIT's `clock`.
    pub fn on_clock(self, clock: ClockSource) -> Self {
        Self { clock, ..self }
    }
}

/// The engines' models a page's name follows: MDL2 MODAL's, the model
/// page TAPE's machine, a DRUM pad's page its pad and machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Models {
    pub modal: ResonatorMode,
    pub tape: TapeMachine,
    pub pad: Option<(PadId, PadMachine)>,
}

impl Default for Models {
    fn default() -> Self {
        ResonatorMode::from_u8(0).into()
    }
}

impl From<ResonatorMode> for Models {
    fn from(modal: ResonatorMode) -> Self {
        Models {
            modal,
            tape: TapeMachine::Walk,
            pad: None,
        }
    }
}
