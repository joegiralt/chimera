// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg_attr(
    not(all(
        feature = "bench-algo",
        feature = "bench-routing",
        feature = "bench-memory",
        feature = "bench-stress",
        feature = "bench-orbit",
        feature = "bench-tape",
        feature = "bench-prism"
    )),
    allow(
        dead_code,
        unused_imports,
        reason = "each bench area builds alone and uses only its own helpers"
    )
)]
//! The bench on the unit, an area a build (`bench-algo`, `bench-routing`,
//! `bench-memory`, `bench-stress`, `bench-orbit`, `bench-tape`, `bench-prism`): all of it
//! no longer fits FLASH beside the synth. What an area leaves out is dead
//! here; clippy checks every area at once.

use core::hint::black_box;
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicBool, Ordering};

use chimera_board::{Display, bench_screen};
use chimera_core::console::Report;
use chimera_core::ui::fmt::FmtBuf;
use chimera_core::ui::{draw, theme};
use chimera_engine::addr::{BlockRef, Op, ParamAddr};
use chimera_engine::audio_out::{DacSample, interleave};
use chimera_engine::dsp::SendLevel;
use chimera_engine::dsp::algo::algorithms::AlgoId;
use chimera_engine::dsp::algo::env::{EnvCoefs, EnvRates, OpEnv};
use chimera_engine::dsp::algo::kernel::{Kernel, KernelBlock, KindBlock, OpBlock, SAMPLE_SCALE};
use chimera_engine::dsp::algo::kinds::{Kinds, OpKind};
use chimera_engine::dsp::algo::params::{AlgoOpParams, AlgoParams};
use chimera_engine::dsp::algo::plan::{EvalPlan, OPS};
use chimera_engine::dsp::algo::tx::FEEDBACK_CYCLES;
use chimera_engine::dsp::algo::waves::WaveId;
use chimera_engine::dsp::comp::Ratio;
use chimera_engine::dsp::engines::{EngineSlot, SlotKind};
use chimera_engine::dsp::filter::{FilterKind, FilterMode, K2040Voice};
use chimera_engine::dsp::fx_bus::{FX_SENDS, FxBus, FxParams};
use chimera_engine::dsp::modal::{
    BankModes, CHORD_COUNT, ModalEngine, ModalParams, ResonatorMode, SymPool,
};
use chimera_engine::dsp::modulator::{EnvForm, EnvSlot, EnvType, Func, Glide, LfoForm, LfoType};
use chimera_engine::dsp::rev::extra_cost;
use chimera_engine::dsp::rev::sync::Tempo;
use chimera_engine::dsp::reverb::ReverbType;
use chimera_engine::dsp::tape_engine::read::{DESC_LEN, Descriptor, MIN_SOURCE_FRAMES, Shape};
use chimera_engine::dsp::tape_engine::{
    COST_STREAM, Direction, StretchType, TapeMachine, TapeModel, Tron, wave,
};
use chimera_engine::dsp::va::VaMode;
use chimera_engine::dsp::va::noise::NoiseKind;
use chimera_engine::dsp::voice::Voice;
use chimera_engine::dsp::voice_fx::params::FxType;
#[cfg(feature = "bench-algo")]
use chimera_engine::factory::{Demo, demo_sound};
use chimera_engine::factory::{FACTORY_LEN, factory_sound};
use chimera_engine::hw::{
    BASE_VOICES, BLOCK_SIZE, BlockBudget, Cost, MAX_PARTS, MAX_VOICES, SAMPLE_RATE, STREAM_VOICES,
    SampleBudget, VOICE_RAM_BUDGET,
};
use chimera_engine::instrument::{
    AudioShared, DacBlocks, Instrument, MixState, NoteOrigin, PartAudio, mix_parts,
};
use chimera_engine::modulation::{CUTOFF, FixedCol, MAX_MOD_SOURCES, ModSource, ModState, VCA};
use chimera_engine::note_queue::{NoteEvent, NoteKind};
#[cfg(feature = "orbit")]
use chimera_engine::orbit::runner::OrbitRunner;
use chimera_engine::params::{
    EngineType, EnvParams, FilterParams, OutParams, ParamSnapshot, Steal,
};
use chimera_engine::part::{DacPair, PartParams};
use chimera_engine::part_eq::{LoCut, PartEq, Tilt};
use chimera_engine::preset::{Performance, Sound};
use chimera_engine::project::{NEW_PARTS, Project, SlotId, SourceId, SourceRef, project_crc};
use chimera_engine::scope::{ScopeFrame, ScopeWriter, scope_buffer};
use chimera_engine::source_table::{AudioToken, GateView};
use chimera_engine::stream::port::{StreamCard, Streams};
use chimera_engine::stream::ring::{AudioSide, CardSide};
use chimera_engine::stream::stats::StreamStats;
use chimera_engine::stream::units::{AudioBlocks, Frames, SlotIdx, SourceRate};
use chimera_engine::sym_alloc::SymAlloc;
use chimera_engine::taps::TapOp;
use chimera_engine::triple::{TripleBuffer, Writer};
use chimera_engine::voice_alloc::StreamVoice;
use chimera_engine::{MidiChannel, MidiNote, Velocity};
use chimera_engine::{
    dsp::knobs::{KnobPublisher, Knobs},
    dsp::lfo::LfoClock,
    project::Loads,
    tracked::Tracked,
};
use chimera_hal::card_bus::CardBus;
use cortex_m::peripheral::DWT;
use embedded_graphics_core::pixelcolor::Rgb565;

use crate::audio::engine;
use chimera_board::clocks::{self, Clocks};
#[cfg(feature = "orbit")]
use chimera_board::orbit::SAMPLE_RATE_NZ;

mod fx;
mod kernel;
mod pages;
mod patches;
mod prism;
mod recorder;
mod rig;
mod routing;
mod stream;
mod stress;
mod tape;
use fx::*;
use kernel::*;
use pages::*;
use patches::*;
#[cfg(feature = "bench-prism")]
use prism::prism_pages;
use recorder::*;
use rig::*;
use routing::*;
use stream::*;
use stress::*;
use tape::*;

/// The bench's screens as text, `# TRUNCATED` past this: ROUTING's rows
/// alone pass 6 KB and VA's MODEs by note 4 KB more, so a build with it
/// takes 16 KB (TAPE, ROUTING and
/// STRESS together fit D2); without it 6 KB. ALGO's took seven trims to
/// 5,152 B as its D2 filled, until the card bench's histogram left D2
/// (ADR 0306): the floor keeps that room now.
pub const BENCH_TEXT_LEN: usize = if cfg!(feature = "bench-routing") {
    16384
} else {
    6144
};
type Text = Report<BENCH_TEXT_LEN>;

// A `static mut`, not a `singleton!`: that builds its value on the caller's
// stack before moving it in, 6 KB on `synth`'s frame. In AXI (`.uninit`,
// NOLOAD) wherever the bench's margin has room, so the 12 voices keep D2
// (ADR 0341); in D2 for ALGO, whose AXI holds its kernel tables instead.
// Nothing times it.
#[cfg_attr(feature = "bench-algo", unsafe(link_section = ".ram_d2.voices"))]
#[cfg_attr(
    not(feature = "bench-algo"),
    unsafe(link_section = ".uninit.bench_report")
)]
static mut REPORT: MaybeUninit<Text> = MaybeUninit::uninit();
static REPORT_TAKEN: AtomicBool = AtomicBool::new(false);

/// The bench in bank 2 (ADR 0194), at `BENCH_DOOR_ADDR`: all of this
/// module is (`bank2.x`'s `bench` glob), so bank 1 enters it only here.
#[repr(C)]
pub struct BenchDoor {
    magic: u32,
    pub(crate) enter: Enter,
}

/// `BenchDoor::enter`: `run` on the report, and its text.
pub type Enter = fn(
    &mut Display,
    Clocks,
    &mut Project,
    &mut AudioToken,
    chimera_board::shared::ItcmZeroed,
    chimera_board::BenchRings<'_>,
) -> &'static str;

/// `BenchDoor::magic`.
pub const BENCH_MAGIC: u32 = u32::from_le_bytes(*b"B2BN");

impl BenchDoor {
    #[inline(always)]
    pub fn magic(&self) -> u32 {
        self.magic
    }
}

#[unsafe(link_section = ".bank2.door.bench")]
#[used]
static BENCH_DOOR: BenchDoor = BenchDoor {
    magic: BENCH_MAGIC,
    enter,
};

fn enter(
    display: &mut Display,
    clk: Clocks,
    project: &mut Project,
    sources: &mut AudioToken,
    itcm: chimera_board::shared::ItcmZeroed,
    rings: chimera_board::BenchRings<'_>,
) -> &'static str {
    let report = take_report().expect("bench report taken once");
    run(display, clk, (project, sources), itcm, rings, report);
    let report: &'static Text = report;
    report.as_str()
}

/// The report, once: `run` writes it, the console reads it from then on.
fn take_report() -> Option<&'static mut Text> {
    if REPORT_TAKEN.swap(true, Ordering::AcqRel) {
        return None;
    }
    // SAFETY: the flag lets exactly one caller past, so this is the only
    // reference to `REPORT` ever made. Its section is NOLOAD (D2 or AXI,
    // as above), so it is zeroed here, in place: a `Report` of all zero
    // bytes is an empty one (its bytes, a zero length, not cut).
    unsafe {
        let r = &mut *addr_of_mut!(REPORT);
        r.as_mut_ptr().write_bytes(0, 1);
        Some(r.assume_init_mut())
    }
}

/// The bench plays no pool source: its TAPE rows are refused, as before.
const NO_POOL: GateView<'static> = GateView::empty();
const WARM_BLOCKS: u32 = 8;
/// A row that sets another reverb TYPE than the fresh bus's QUAD warms
/// through the switch to it (15 + 4 + 15 blocks) before it is timed.
const SWITCH_WARM: u32 = 34;
const TIMED_BLOCKS: u32 = 64;
/// MIX DRY's and the wakes' warm-up: past QUAD's 726 blocks to an idle ring.
const DRY_WARM: u32 = 1024;
#[cfg(feature = "bench-stress")]
const TAIL_FED: u32 = 128;
#[cfg(feature = "bench-stress")]
const TAIL_WARM: u32 = 6_000; // 8 s
const HOLD_SECONDS: u32 = 30;
const ROWS: usize = 10;
/// The TAPE row only with `master-tape` (ADR 0055).
const FX_ROWS: usize = if cfg!(feature = "master-tape") { 10 } else { 9 };

#[expect(
    clippy::unnecessary_safety_comment,
    reason = "the SAFETY text is the unsafe link_section's"
)]
// SAFETY: ".uninit" is NOLOAD, so this holds garbage at boot; sound
// because it is `MaybeUninit` and `run` writes it before any read. In AXI,
// above the bench's margin (D2 is full beside ALGO's kernel rows): the
// bench's scope is never timed.
#[unsafe(link_section = ".uninit.bench_scope")]
static mut SCOPE: MaybeUninit<TripleBuffer<ScopeFrame>> = MaybeUninit::uninit();
#[expect(
    clippy::unnecessary_safety_comment,
    reason = "the SAFETY text is the unsafe link_section's"
)]
// SAFETY: ".ram_d2.voices" is NOLOAD, so this holds garbage at boot; sound
// because it is `MaybeUninit` and `time_rebuild` builds it in place before
// any read. In D2 with the `Instrument`, as a voice's slot is.
#[unsafe(link_section = ".ram_d2.voices")]
static mut SLOT: MaybeUninit<EngineSlot> = MaybeUninit::uninit();
// The STRESS LOAD rows' Sound and the UI's side of the knobs, as a load
// publishes them (ADR 0115). In D2, out of AXI's margin; NOLOAD, built in
// place by `stress` before any read.
#[unsafe(link_section = ".ram_d2.voices")]
static mut LOADING: MaybeUninit<(Tracked<Sound>, KnobPublisher)> = MaybeUninit::uninit();

/// `LOADING` built afresh, in place: out of line, so the publisher's 2 KB
/// is never on `stress`'s frame (the stack check's 8 KB a step).
#[inline(never)]
fn loading() -> &'static mut (Tracked<Sound>, KnobPublisher) {
    // SAFETY: the bench is the only user of `LOADING` (see `run`), one
    // `stress` at a time, and `write` builds it whole before any read.
    unsafe { &mut *addr_of_mut!(LOADING) }.write((
        Tracked::fresh(Sound::init(EngineType::Algo)),
        KnobPublisher::new(),
    ))
}

/// The STRESS LOAD rows: a Sound loaded every UI frame, preset browsing.
const LOAD_EVERY: u32 = 12;
static mut SYM: SymAlloc = SymAlloc::new();

/// Rebuilds and note-ons timed, each averaged.
const ROUNDS: u32 = 16;
/// Render-to-idle gives up after 10 s of blocks: a voice stuck on.
const IDLE_BLOCKS: u32 = 10 * SAMPLE_RATE / BLOCK_SIZE as u32;

// Not inlined, so its frame never adds to `main`'s.
#[inline(never)]
pub fn run(
    display: &mut Display,
    clocks: Clocks,
    (project, sources): (&mut Project, &mut AudioToken),
    itcm: chimera_board::shared::ItcmZeroed,
    rings: chimera_board::BenchRings<'_>,
    report: &mut Text,
) {
    #[cfg(feature = "bench-memory")]
    let proj_crc = time_project_crc(project);
    #[cfg(not(feature = "bench-memory"))]
    let proj_crc = 0;
    let rec = &mut Recorder { display, report };
    title(rec, clocks);
    // SAFETY: the bench runs once from `main`, before `engine::init` and
    // before any interrupt is unmasked, so it is the only user of the
    // engine's slots, the audio buffer's and its own statics; its references
    // are gone when it returns, before `take_audio` and `engine::init`.
    let (inst_slot, fx_slot, shared_slot, scope_w) = unsafe {
        let (i, f) = engine::slots();
        let (w, _unread) = (&mut *addr_of_mut!(SCOPE)).write(scope_buffer()).split();
        (i, f, chimera_board::shared::bench_audio(itcm), w)
    };
    let (scope, dac) = rig_io(scope_w);
    #[cfg(feature = "bench-tape")]
    {
        tape_page(
            (&mut *inst_slot, &mut *fx_slot, &mut *shared_slot),
            (&mut *scope, sources),
            project,
            rec,
        );
        hold(clocks);
        stream_page(
            (&mut *inst_slot, &mut *fx_slot, &mut *shared_slot),
            (&mut *scope, sources),
            project,
            rings,
            rec,
        );
        hold(clocks);
    }
    #[cfg(not(feature = "bench-tape"))]
    let _ = (sources, rings);
    algo_pages(
        clocks,
        (inst_slot, fx_slot, shared_slot, scope, dac),
        project,
        rec,
        proj_crc,
    );
}

/// A row's cycles per sample at 1..=`MAX_VOICES` notes, and how many
/// voices its per-voice figure spans: those that rang a Sympathetic set at
/// the most notes, or with none ringing, those that sounded.
#[derive(Clone, Copy)]
struct Counts {
    /// Cycles a sample at 0..=`MAX_VOICES` voices; a `u16` (a sample's cycles
    /// never reach 65,536) so the 13 counts of every row stay small on
    /// `algo_pages`' frame (the stack check's 8 KB a step, ADR 0341).
    cycles: [u16; MAX_VOICES + 1],
    /// Each count's costliest block, cycles a sample.
    worst: [u16; MAX_VOICES + 1],
    spans: usize,
    /// `Voice::cost` of the row's Sound and routes, a voice: the bill its
    /// `/VOICE` answers.
    bill: u32,
}

impl Default for Counts {
    fn default() -> Self {
        Self {
            cycles: [0; MAX_VOICES + 1],
            worst: [0; MAX_VOICES + 1],
            spans: MAX_VOICES,
            bill: 0,
        }
    }
}

impl Counts {
    fn add(&mut self, notes: usize, (cycles, worst, spans, bill): (u32, u32, usize, u32)) {
        self.cycles[notes] = u16::try_from(cycles).unwrap_or(u16::MAX);
        self.worst[notes] = u16::try_from(worst).unwrap_or(u16::MAX);
        self.spans = spans;
        self.bill = bill;
    }

    /// A count saturated its `u16`: shown as OVER, never 65,535.
    fn over(&self) -> bool {
        self.cycles
            .iter()
            .chain(&self.worst)
            .any(|&c| c == u16::MAX)
    }

    /// The cost of a voice that sounds, or for Sympathetic that rings:
    /// from one note to as many as that (the pool rings at most 4; the
    /// notes past play bare, cheaper, and would dilute the slope).
    fn per_voice(&self) -> u32 {
        let k = self.spans.clamp(2, MAX_VOICES);
        u32::from(self.cycles[k].saturating_sub(self.cycles[1])) / (k as u32 - 1)
    }

    /// `per_voice` of the costliest blocks, rounded up: a voice's worst
    /// marginal cost (private #883).
    fn worst_voice(&self) -> u32 {
        let k = self.spans.clamp(2, MAX_VOICES);
        u32::from(self.worst[k].saturating_sub(self.worst[1])).div_ceil(k as u32 - 1)
    }
}

fn hold(clocks: Clocks) {
    for _ in 0..HOLD_SECONDS {
        clocks::delay_us(clocks.cpu_hz, 1_000_000);
    }
}
