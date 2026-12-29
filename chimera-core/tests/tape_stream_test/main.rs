// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A streamed WALK (slice 1 § 10.2): a source held as heads, the rest read
//! off a `TestCard` through the voice's ring, plays as the same source held
//! whole; a late card drops out and comes back cleanly; a chord's burst
//! holds behind 100 ms heads; a short loop in a head never asks the card.

// TAPE's DSP as bank 1 builds it: under `bank2` the engine is the door's
// proxy (tape_proxy_test), and none of this links (private #811).
#![cfg(not(feature = "bank2"))]

#[path = "../common/mod.rs"]
mod common;

use chimera_core::dsp::tape_engine::TapeMachine;
use chimera_core::dsp::tape_engine::Way;
use chimera_core::project::PartId;
use chimera_core::stream::units::{Cents, SourceRate};
use core::mem::MaybeUninit;
use core::num::NonZeroU32;
use core::sync::atomic::Ordering;

use chimera_core::addr::{BlockRef, ParamAddr};
use chimera_core::dsp::engines::EngineSlot;
use chimera_core::dsp::tape_engine::heads::{
    Bounds, Dir, Sizing, shortest, window_end, window_end_min, window_start,
};
use chimera_core::dsp::tape_engine::read::SourceView;
use chimera_core::dsp::tape_engine::{
    COST_STREAM, Direction, FADE_HOLD, INC_MAX, Retrig, SliceCode, TapeEngine, TapeEngineParams,
    Wow, inc, ratio_max, tape_runs,
};
use chimera_core::hw::{STREAM_VOICES, SampleBudget};
use chimera_core::instrument::NoteOrigin;
use chimera_core::mod_path::ModDestRegistry;
use chimera_core::modulation::{ModSource, ModState};
use chimera_core::note_queue::{BendEvent, NoteEvent, NoteKind};
use chimera_core::orbit::ring::Harmony;
use chimera_core::params::{EngineType, PitchParams, Steal};
use chimera_core::part::{Held, LiveSnap, PartMode};
use chimera_core::project::SourceId;
use chimera_core::source_table::GateView;
use chimera_core::storage::SourceRef;
use chimera_core::stream::admit::{STREAM_BUDGET_BPS, WOW_CENTS, bill, head_frames};
use chimera_core::stream::cursor::{DROP_FADE, QUIET_FADE};
use chimera_core::stream::layout::CHUNK_FRAMES;
use chimera_core::stream::port::{StreamCard, StreamPort, Streams};
use chimera_core::stream::ring::{AudioSide, Rings, ThirdSlots};
use chimera_core::stream::stage::heads_for;
use chimera_core::stream::test_card::TestCard;
use chimera_core::stream::units::AudioBlocks;
use chimera_core::voice_alloc::StreamVoice;
use chimera_core::{MidiNote, Velocity};
use chimera_hal::card_bus::{CardFault, Quiet};
use chimera_hal::{BLOCK_SIZE, Ms};
use chimera_theory::{Chord, Key, PitchClass, Quality, Scale};
use common::tape::{OneSource, held_plain, sine};
use common::{InstRig, XorShift, init_params};

mod admission;
mod bills;
mod faults;
mod render;
mod reserves;
mod slots;
mod steals;

const SR: u32 = chimera_hal::SAMPLE_RATE;
const RATE: u16 = 24_000;
const HZ: SourceRate = SourceRate::new(RATE).unwrap();
/// 30 s at 24 kHz.
const FRAMES: u32 = 720_000;
const FILE: NonZeroU32 = NonZeroU32::new(FRAMES).unwrap();
/// `HEAD_MS`, and room for XFADE's 100 ms before the loop.
const HF: u32 = 4_800;
const V: StreamVoice = StreamVoice::ALL[0];

/// A deck on its voice's strip, latched to source 0 (`OneSource`'s).
fn deck(slot: &mut MaybeUninit<TapeEngine>) -> &mut TapeEngine {
    let e = TapeEngine::init_in_place(slot);
    e.seed(3);
    e.latch(SourceId::ALL[0]);
    e
}

/// The rings, one card serving them, and the block clock.
struct Stream<'r> {
    rings: &'r Rings,
    audio: AudioSide<'r>,
    card: TestCard<'r>,
    now: u32,
}

impl<'r> Stream<'r> {
    fn new(rings: &'r Rings, third: &'r ThirdSlots, whole: &[u8], latency: u32) -> Stream<'r> {
        let (audio, card) = rings.sides(third).unwrap();
        Stream {
            rings,
            audio,
            card: TestCard::new(card, whole, latency),
            now: 0,
        }
    }

    /// The card's turn between blocks.
    fn serve(&mut self) {
        self.card.serve(self.rings, AudioBlocks::new(self.now));
    }

    /// Voice `v`'s port this block.
    fn with<R>(&mut self, v: StreamVoice, f: impl FnOnce(&mut StreamPort<'_, '_>) -> R) -> R {
        let mut turn = self.audio.turn();
        let mut port = self.card.port(&mut turn, v, AudioBlocks::new(self.now));
        f(&mut port)
    }

    fn stat(&self, f: impl Fn(&chimera_core::stream::stats::StreamStats) -> u32) -> u32 {
        f(&self.card.stats)
    }
}

fn rings() -> (Box<Rings>, Box<ThirdSlots>) {
    (Box::new(Rings::new()), Box::new(ThirdSlots::new()))
}

/// Where a note on `p` starts reading, and where its loop's fade first
/// reads (XFADE capped at 100 ms, a few frames early for the floor's
/// speed), as the deck works them out.
fn heads_at(p: &TapeEngineParams, frames: u32, note: u8) -> [u32; 2] {
    let ws = window_start(p.start, NonZeroU32::new(frames).unwrap());
    let fast = inc(
        HZ,
        MidiNote::clamped(note),
        Cents::ZERO,
        Cents::new(p.root),
        SR,
    )
    .get()
        * 1.02;
    let floor = shortest(HZ, fast.min(INC_MAX));
    let we = window_end_min(ws, p.end, frames, floor);
    let b = Bounds::of_min(ws, we, sizing(p), HZ, floor);
    let lx = b.lx().min(u32::from(RATE) / 10);
    [ws, b.ls().saturating_sub(lx + 8)]
}

fn sizing(p: &TapeEngineParams) -> Sizing {
    Sizing {
        size: p.size,
        place: p.position,
        xfade: p.xfade,
    }
}

fn params(mode: Direction, start: f32, end: f32) -> TapeEngineParams {
    TapeEngineParams {
        machine: TapeMachine::Walk,
        direction: mode,
        start,
        end,
        tape: 1.0,
        age: 0.5,
        slice: SliceCode::OFF,
        ..TapeEngineParams::default()
    }
}

// Admission and refusals at note-on (slice 1 § 5.5, § 2.3).

/// An instrument whose voices stream through one card, on time.
struct Played<'r> {
    rig: InstRig,
    st: Stream<'r>,
    src: OneSource,
    /// A source the card's lookup gives 100 frames.
    short: Option<SourceId>,
}

impl<'r> Played<'r> {
    /// Every Part's wheel full up: its notes bill their whole bend range
    /// (admission bills the bend in use, private #698).
    fn wheel_up(&mut self) {
        for i in 0..self.rig.shared.parts.len() {
            let channel = self.rig.shared.parts[i].mix.channel;
            self.rig.inst.bend(BendEvent {
                channel,
                value: 8191,
            });
        }
    }

    /// Parts `parts` play TAPE `p` on `src`'s streamed row, one MIDI
    /// channel each; the CPU never refuses.
    fn new(st: Stream<'r>, src: OneSource, parts: &[(usize, TapeEngineParams)]) -> Played<'r> {
        let mut rig = InstRig::with_budget(SampleBudget::for_cpu(u32::MAX));
        for &(q, p) in parts {
            *rig.shared.parts[q].params = init_params(EngineType::Tape);
            *rig.shared.parts[q].params.tape_mut().expect("a TAPE Sound") = p;
            // No routes: a bill's reach is the bend's alone.
            *rig.shared.parts[q].mod_state = ModState::from_registry(&ModDestRegistry::new(), 8);
            rig.shared.parts[q].source = Some(src.id);
        }
        Played {
            rig,
            st,
            src,
            short: None,
        }
    }

    /// `f` with this block's view and the voices' ports.
    fn ported<R>(
        &mut self,
        f: impl FnOnce(&mut InstRig, &GateView<'_>, &mut Streams<'_, '_>) -> R,
    ) -> R {
        let (frames, short) = (self.st.card.frames(), self.short);
        let lookup = move |id: SourceId| {
            Some(if Some(id) == short {
                chimera_core::stream::units::Frames::new(100)
            } else {
                frames
            })
        };
        let view = self.src.view();
        let mut s = Streams {
            audio: &mut self.st.audio,
            card: StreamCard {
                frames: &lookup,
                now: AudioBlocks::new(self.st.now),
                bus: &self.st.card.bus,
                stats: &self.st.card.stats,
                pend: || {},
                loud: Default::default(),
            },
        };
        f(&mut self.rig, &view, &mut s)
    }

    fn note(&mut self, part: usize, note: u8, kind: NoteKind) {
        self.ported(|rig, view, s| {
            let ev = NoteEvent {
                channel: rig.shared.parts[part].mix.channel,
                note: MidiNote::new(note).unwrap(),
                kind,
            };
            rig.inst
                .handle_streamed(ev, &rig.shared, NoteOrigin::Live, view, s);
        });
    }

    fn on(&mut self, part: usize, note: u8) {
        self.note(part, note, NoteKind::On(Velocity::DEFAULT));
    }

    fn off(&mut self, part: usize, note: u8) {
        self.note(part, note, NoteKind::Off);
    }

    fn block(&mut self) {
        self.st.serve();
        let now = Ms(self.st.now);
        self.ported(|rig, view, s| {
            rig.inst.render_streamed(
                &mut rig.fx,
                &mut rig.dac,
                &rig.shared,
                &mut rig.scope,
                view,
                s,
            );
            s.answer_quiet(now);
        });
        self.st.now += 1;
    }

    /// The voice booked for `note` on Part `part`.
    fn voice_of(&self, part: usize, note: u8) -> Option<usize> {
        self.rig.inst.allocator().slots().iter().position(|s| {
            s.part() == Some(PartId::ALL[part]) && s.note().map(MidiNote::get) == Some(note)
        })
    }

    fn booked(&self) -> usize {
        let slots = self.rig.inst.allocator().slots();
        slots.iter().filter(|s| !s.is_free()).count()
    }

    /// What the voices' bills sum to.
    fn billed(&self) -> u32 {
        self.rig
            .inst
            .stream_bills()
            .iter()
            .flatten()
            .map(|b| b.get())
            .sum()
    }
}

/// WALK ONE at FADE HOLD from START 0: note-off doesn't end it.
fn one_hold() -> TapeEngineParams {
    TapeEngineParams {
        drag: FADE_HOLD,
        tape: 0.0,
        age: 0.0,
        ..params(Direction::Forward, 0.0, 1.0)
    }
}

/// What a note-on of `note` bills on `p` with only the bend's range, and
/// wow while TAPE runs.
fn bill_of(p: &TapeEngineParams, note: u8, bend: u8) -> u32 {
    let wow = if tape_runs(p.tape, false) {
        WOW_CENTS
    } else {
        Cents::ZERO
    };
    let n = MidiNote::new(note).unwrap();
    bill(
        HZ,
        ratio_max(p, n, wow, Cents::new(f32::from(bend) * 100.0)),
    )
    .get()
}

fn chord(root: PitchClass, q: Quality) -> Harmony {
    Harmony {
        key: Key::new(PitchClass::A, Scale::MINOR),
        chord: Chord::new(root, q),
    }
}

/// Voice `v`'s speed, cap and paid ratio, all as read ratios.
fn speeds(pl: &Played<'_>, v: usize) -> (f32, f32, f32) {
    let EngineSlot::Tape(t) = pl.rig.inst.voice(v).slot() else {
        panic!("a TAPE voice");
    };
    let (wants, cap) = t.speed().expect("a streamed deck");
    let paid = pl.rig.inst.stream_bills()[v].unwrap().get() as f32;
    let k = SR as f32 / f32::from(RATE);
    (
        wants * k,
        cap * k,
        paid / (f32::from(RATE) * 1.5 * 4_608.0 / 4_032.0),
    )
}

/// Eight held streamed notes that fill the card, and two let go.
fn eight_held(released: &[u8]) -> (Played<'static>, u32) {
    held_notes(50..58, released)
}

/// Held streamed notes `notes` on Part 1, `released` let go.
fn held_notes(notes: core::ops::Range<u8>, released: &[u8]) -> (Played<'static>, u32) {
    let whole = held_plain(&sine(RATE, 300.0, FRAMES), RATE);
    let (rings, third) = rings();
    let (rings, third) = (Box::leak(rings), Box::leak(third));
    let st = Stream::new(rings, third, &whole, 0);
    let p = TapeEngineParams {
        tape: 0.0,
        ..one_hold()
    };
    let src = OneSource::new(&st.card.held(&[0], HF));
    let mut pl = Played::new(st, src, &[(0, p)]);
    for n in notes {
        pl.on(0, n);
    }
    for _ in 0..10 {
        pl.block();
    }
    for &n in released {
        pl.off(0, n);
        pl.block();
    }
    let billed = pl.billed();
    (pl, billed)
}

fn reserve(n: u8) -> chimera_core::voice_limit::Reserve {
    chimera_core::voice_limit::Reserve::new(chimera_core::voice_limit::VoiceCount::new(n).unwrap())
}
