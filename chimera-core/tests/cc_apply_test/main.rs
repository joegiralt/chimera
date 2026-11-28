// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Mapped CCs move the Sound in the UI (spec §§ 5-7): through the
//! encoder's edit path, ramped over the gap between CCs, and never more
//! than `MOVES − 1` knob moves in flight a Part, so the audio never lands
//! the knobs. A `UiState` is published to a real `Instrument` as the
//! shells do: one publish a pass, the audio's blocks between, or none.

#![cfg(feature = "midi-map")]

#[path = "../common/mod.rs"]
mod common;
#[path = "../screen/mod.rs"]
mod screen;

use chimera_core::addr::{BlockRef, Blocks, Op, ParamAddr};
use chimera_core::block::{ParamKind, ParamSpec};
use chimera_core::dsp::algo::kinds::OpKind;
use chimera_core::dsp::algo::params::AlgoOpParams;
use chimera_core::dsp::algo::plan::OPS;
use chimera_core::dsp::fx_bus::FxBus;
use chimera_core::dsp::knobs::{KNOBS, Knob, KnobPublisher, MOVES, coeff};
use chimera_core::dsp::modal::ModalParams;
use chimera_core::dsp::va::VaParams;
use chimera_core::hw::{CPU_HZ_REV_V, SampleBudget};
use chimera_core::instrument::{AudioShared, DacBlocks, Instrument};
use chimera_core::midi_in::{
    CTRL_RING_LEN, CTRL_USB_LEN, Cc, CcEvent, CtrlEvent, CtrlPorts, CtrlRing,
};
use chimera_core::midi_map::{Input as MapInput, Mappable, Span};
use chimera_core::note_queue::{NoteEvent, NoteKind};
use chimera_core::params::{EngineType, FilterParams};
use chimera_core::preset::Sound;
use chimera_core::project::{
    Confirmed, Line, LoadLink, PartFrom, PartId, PartSource, ProjectSource, ProjectStatus,
    ReplaceGuard, SoundStatus, sound_status,
};
use chimera_core::scope::ScopeWriter;
use chimera_core::storage::{Card, SystemSync};
use chimera_core::ui::UiState;
use chimera_core::ui::animation::{FRAME_MS, UiTick};
use chimera_core::ui::block_registry::{ALGO_OP_PAGES, FILTER, VA_HOME};
use chimera_core::ui::busy::ToastStep;
use chimera_core::ui::nav::PartChain;
use chimera_core::{MidiChannel, MidiNote, Velocity};
use chimera_hal::testkit::MemStore;
use chimera_hal::{ButtonId, EncoderId, Ms, SAMPLE_RATE};
use screen::{Input, feed};

mod learning;
mod loads;
mod moves;
mod publishes;
mod refusals;
mod rings;
mod shows;
mod sweeps;

const P1: PartId = PartId::ALL[0];
const P2: PartId = PartId::ALL[1];
const CUTOFF: ParamAddr = ParamAddr::new(BlockRef::Filter, FilterParams::CUTOFF);
const TYPE: ParamAddr = ParamAddr::new(BlockRef::Filter, FilterParams::KIND);
const WAVE_A: ParamAddr = ParamAddr::new(BlockRef::AlgoOp(Op::A), AlgoOpParams::WAVE);
const RESO: ParamAddr = ParamAddr::new(BlockRef::Filter, FilterParams::RESONANCE);
const WAVE1: ParamAddr = ParamAddr::new(BlockRef::Va, VaParams::WAVE1);
const VA_MODE: ParamAddr = ParamAddr::new(BlockRef::Va, VaParams::MODE);
const STRUCTURE: ParamAddr = ParamAddr::new(BlockRef::Modal, ModalParams::STRUCTURE);

/// A UI pass: 4 ms, three 1.33 ms audio blocks.
const PASS_MS: u32 = 4;
const PASS_BLOCKS: usize = 3;

/// The fast turn's largest stored jump in one block, a tenth of the
/// range (`param_motion_test::a_fast_turn_of_every_knob_glides`).
const FAST_JUMP: f32 = 0.1;

fn spec(a: ParamAddr) -> &'static ParamSpec {
    a.spec().unwrap()
}

/// A UI, published each pass to an `Instrument`, with the most knob moves
/// of Part 1 the audio took in one block, and whether it has taken the
/// last publish.
struct Bench {
    ui: Box<UiState>,
    shared: Box<AudioShared>,
    inst: Box<Instrument>,
    fx: Box<FxBus>,
    dac: Box<DacBlocks>,
    scope: ScopeWriter,
    knobs: Box<KnobPublisher>,
    now: u32,
    seen: u32,
    most: u32,
    taken: bool,
}

impl Bench {
    /// Part 1 on `s`, sustained.
    fn new(mut s: Sound) -> Self {
        s.params.envelopes[0].sustain = 1.0;
        let mut ui = Box::new(crate::screen::stack_ui());
        screen::init_part(&mut ui, P1);
        let was = PartChain::of(&ui.project().part(P1).sound);
        **ui.project_mut().edit_part(P1).sound = s;
        ui.replaced_for_test(was);
        let mut b = Self {
            ui,
            shared: Box::new(AudioShared::default()),
            inst: Box::new(Instrument::new(
                SAMPLE_RATE,
                SampleBudget::for_cpu(CPU_HZ_REV_V),
            )),
            fx: Box::new(FxBus::new()),
            dac: Box::new(DacBlocks::new()),
            scope: common::scope_writer(),
            knobs: Box::new(KnobPublisher::new()),
            now: 1_000,
            seen: 0,
            most: 0,
            taken: true,
        };
        b.publish();
        b.reset_most();
        b
    }

    fn algo() -> Self {
        Self::new(Sound::plain_init(EngineType::Algo))
    }

    fn ch(&self, p: PartId) -> MidiChannel {
        self.ui.project().part(p).mix.channel
    }

    fn map(&mut self, p: PartId, cc: u8, a: ParamAddr) {
        let s = self.ui.project_mut().edit_part(p).sound;
        s.map
            .learn(MapInput::cc(cc).unwrap(), Mappable::new(a).unwrap())
            .unwrap();
    }

    fn ev(&self, p: PartId, cc: u8, value: u8) -> CcEvent {
        CcEvent {
            channel: self.ch(p),
            cc: Cc::new(cc).unwrap(),
            value,
        }
    }

    /// One pass `ms` on: the CCs, a frame of input, a publish, the blocks.
    fn pass_with(&mut self, ccs: Vec<CcEvent>, input: Option<Input>, ms: u32, blocks: usize) {
        self.now += ms;
        // As the shells: the hand first, then the CCs in the room it left.
        if let Some(i) = input {
            feed(&mut self.ui, i);
        }
        self.ui.hear_ccs(ccs.into_iter(), Ms(self.now), self.taken);
        self.publish();
        for _ in 0..blocks {
            self.render();
        }
    }

    /// One audio block: it takes the publish, every move since it last did.
    fn render(&mut self) {
        let c = self.shared.parts[0].knobs.count();
        self.most = self.most.max(c.wrapping_sub(self.seen));
        (self.seen, self.taken) = (c, true);
        self.inst
            .render(&mut self.fx, &mut self.dac, &self.shared, &mut self.scope);
    }

    /// As if the audio had taken every move so far: the count starts now.
    fn reset_most(&mut self) {
        self.seen = self.shared.parts[0].knobs.count();
        self.most = 0;
    }

    /// One 4 ms pass, Part 1's CCs `(cc, value)`.
    fn pass(&mut self, ccs: &[(u8, u8)]) {
        let ev = ccs.iter().map(|&(c, v)| self.ev(P1, c, v)).collect();
        self.pass_with(ev, None, PASS_MS, PASS_BLOCKS);
    }

    fn passes(&mut self, n: usize) {
        for _ in 0..n {
            self.pass(&[]);
        }
    }

    fn publish(&mut self) {
        self.shared
            .update_from_project(self.ui.project(), 0, &mut self.knobs);
        self.taken = false;
    }

    fn note(&mut self) {
        let ev = NoteEvent {
            channel: self.ch(P1),
            note: MidiNote::new(57).unwrap(),
            kind: NoteKind::On(Velocity::DEFAULT),
        };
        self.inst.handle(ev, &self.shared);
        for _ in 0..200 {
            self.render();
        }
    }

    fn stored(&self, p: PartId, a: ParamAddr) -> f32 {
        let part = self.ui.project().read_part(p);
        part.block(a.block).unwrap().get(a.param)
    }

    /// `a`'s stored place, 0..1.
    fn place(&self, p: PartId, a: ParamAddr) -> f32 {
        spec(a).normalize(self.stored(p, a))
    }

    /// Part 1's sounding voice's `a` last block, as a place.
    fn played(&self, a: ParamAddr) -> f32 {
        let busy = self.inst.allocator().slots().map(|s| !s.is_free());
        let v = busy.iter().position(|&b| b).expect("a voice sounds");
        spec(a).normalize(self.inst.played(a)[v])
    }

    /// The active page to `id`, PLUS by PLUS.
    fn go_to_page(&mut self, id: u16) {
        for _ in 0..12 {
            if self.ui.page_def().id == id {
                return;
            }
            feed(&mut self.ui, Input::press(ButtonId::Plus));
        }
        panic!("page {id} not reached");
    }
}

/// The place CC value `v` maps to on a full range.
fn place_of(v: u8) -> f32 {
    v as f32 / 127.0
}

/// 8 continuous knobs Part 1's engine reads, the filter's aside (the
/// hand's, on FLT): every ramp step is a move.
fn eight_knobs() -> Vec<&'static Knob> {
    let k: Vec<_> = KNOBS
        .iter()
        .filter(|k| {
            let m = Mappable::new(k.addr);
            k.addr.block != BlockRef::Filter
                && k.spec.kind == ParamKind::Continuous
                && k.addr.block.voice_reads()
                && m.is_some_and(|m| m.live(EngineType::Algo))
        })
        .take(8)
        .collect();
    assert_eq!(k.len(), 8);
    k
}

const MODEL: ParamAddr = ParamAddr::new(
    BlockRef::TapeEngine,
    chimera_core::dsp::tape_engine::TapeEngineParams::MODEL,
);

/// `a` on Part 1 from where it rests to CC `cc`'s top: ramped over passes,
/// never a jump, and there.
fn ramps_up(b: &mut Bench, cc: u8, a: ParamAddr) {
    let mut was = b.place(P1, a);
    assert!(was < 1.0, "{a:?} rests below the top");
    b.pass(&[(cc, 127)]);
    let (mut steps, mut passes) = (0, 0);
    while b.place(P1, a) < 1.0 {
        passes += 1;
        assert!(passes < 400, "{a:?} never moves");
        b.pass(&[]);
        let now = b.place(P1, a);
        assert!(now >= was, "{a:?} never backs off");
        assert!(now - was < 0.5, "{a:?} jumped {} in a pass", now - was);
        steps += usize::from(now > was);
        was = now;
        assert!(steps < 40, "{a:?} never arrives");
    }
    assert!(steps >= 3, "{a:?} in {steps} steps: a jump, not a ramp");
}

/// The cell's number: the place at the 127 steps a CC has.
fn shown(place: f32) -> u8 {
    (place * 127.0).round() as u8
}
