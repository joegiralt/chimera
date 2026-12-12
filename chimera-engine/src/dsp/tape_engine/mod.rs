// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! TAPE, the sample engine (spec 2026-10-04-tape-core-design, ADR 0093):
//! 12-bit sources held in the pool's arena, played by RAM models.
//!
//! LOOP (Digitakt II manual § Playback modes): the head starts at START,
//! plays forward to the loop's end, then loops under a crossfade that folds
//! inside the loop when it must (`heads`). MOTION walks the loop through the
//! window (Morphagene manual, Organize).
//!
//! END before START (private #369) plays LOOP mirrored, as the Digitakt II's
//! REVERSE LOOP (manual § Playback modes): the head starts at START and
//! runs back toward END; a flip lands at the next wrap. ONESHOT plays the
//! window (or a slice) once; TRON (Mellotron M400) plays toward END while
//! the key is held, its tape running out after SIZE's length. PING-PONG (Polyend
//! Tracker v1.5 § Instrument) turns at each edge with no crossfade, slowing
//! to a stop there over 1 ms so the wave has no corner; new bounds latch at
//! a turn, and a head far outside them moves under a 5 ms fade. SCRUB
//! (Morphagene manual, Slide and Vari-Speed) loops behind a finger that
//! follows POSITION through DRAG; MOTION is its vari-speed. TRANSWAVE
//! (Ensoniq VFX/SD-1 transwaves; PPG Wave and Waldorf Microwave mips) scans
//! a table of single-cycle frames (`wave`). STRETCH plays the source over
//! LENGTH seconds at the key's pitch, in grains (`stretch`, ADR 0204).
//!
//! The engine itself is the `tape` feature's (ADR 0132): a build without
//! it links `off`'s silent stand-in. With `bank2` (the firmware's) the
//! engine, `TapeDeck`, is linked into bank 2 and bank 1 plays it through
//! `proxy` (ADR 0137). The params, sources and UI helpers stay either way.
#![cfg_attr(
    not(feature = "tape"),
    expect(
        dead_code,
        unused_imports,
        reason = "TAPE's engine builds only with tape"
    )
)]

pub mod age;
mod desc;
pub mod drift;
pub mod heads;
pub mod machine;
pub mod oneshot;
pub mod params;
pub mod read;
pub mod run_out;
pub mod scrub;
#[cfg(feature = "tape")]
pub mod span;
pub mod stretch;
pub mod tron;
pub mod warble;
pub mod wave;
pub mod window;

#[cfg(feature = "tape")]
mod events;
#[cfg(feature = "tape")]
mod note;
#[cfg(feature = "tape")]
mod play;
#[cfg(feature = "tape")]
mod render;
#[cfg(feature = "tape")]
mod render_heads;
#[cfg(feature = "tape")]
mod run;
#[cfg(feature = "tape")]
mod start;
#[cfg(feature = "tape")]
mod state;
#[cfg(feature = "tape")]
mod views;

#[cfg(not(feature = "tape"))]
mod off;
#[cfg(not(feature = "tape"))]
pub use off::TapeEngine;
#[cfg(feature = "bank2")]
mod proxy;
#[cfg(feature = "bank2")]
pub use proxy::{TapeDoor, TapeEngine};
/// Without `bank2`, the deck itself (with it, `proxy`'s, ADR 0137).
#[cfg(all(feature = "tape", not(feature = "bank2")))]
pub type TapeEngine = TapeDeck;

use chimera_hal::{BLOCK_SIZE, MidiNote, SAMPLE_RATE};

use crate::dsp::algo::math::{clampf, exp2};
use crate::dsp::delay::{Tap, Transport};
use crate::dsp::ease::Ramp;
use crate::dsp::glide::Glide;
use crate::hw::Cost;
use crate::project::SourceId;
use crate::stream::admit::ReadRatio;
#[cfg(feature = "tape")]
use crate::stream::cursor::Cursor;
use crate::stream::units::{Cents, Inc, SourceRate};
use age::Age;
use drift::{DriftRng, Place as DriftPlace};
use heads::{Bounds, Fade, Ghost, Head, Turn};
use read::{Descriptor, Pos, SourceView};
use warble::Warble;
use wave::Wave;

pub use heads::loop_len;
pub use oneshot::SliceCode;
pub use params::{
    Choice, DIRECTION_NAMES, Direction, Drift, FADE_HOLD, KeyMode, MACHINE_NAMES, MODEL_NAMES,
    MachineIndex, NeedsRam, RetiredModel, Retrig, STRETCH_DEFAULTS, Seeks, StretchKnobs,
    StretchType, TAPE_ENGINE_SPECS, Takes, TapeEngineParams, TapeMachine, TapeModel, Tron, Way,
    Wow, at_root, backward, cuts, drag_s, fade_default, jogs, needs_ram, reads,
};

// Each model's bill: its measured worst a sample, the M7's static count
// (instructions × 1.46 × 1.1, + 12 a head for `inc` 16's misses), rounded
// up to 10 (spec § 5). The bench's cold rows hold them (TAPE Task 14).
/// LOOP either way, its loop's floor (ADR 0211): a pass every 256 output
/// samples or more, its fade summing to 1. A shorter pass, or an
/// equal-power fade, bills `heads::loop_extra` over it at note-on: the
/// unit reads (2026-10-22, TAPE COLD bench, rev V at 480 MHz, less the
/// chain's 36, TAPE's 10 and AGE's 30) a pass every 4 samples 816, every
/// 16 samples 588, and a 40 ms loop's equal-power fade every 62 samples
/// 699; a pass's cost `512 + 1,216 / spw`, an equal-power fade 10 more a
/// sample and 10,500 a pass.
pub const COST_LOOP: Cost = Cost(520);
/// ONESHOT: a short slice's end ramp, retriggered, 135.4 → 229.5. The unit
/// reads 1SHOT 418 (2026-10-22, TAPE COLD bench, rev V at 480 MHz, less the chain's 36, TAPE's 10 and AGE's 30): 345.
pub const COST_ONESHOT: Cost = Cost(345);
/// TRON goes round its window as LOOP does (ADR 0203): LOOP's floor and
/// its bands; struck and let go every block on a 64-frame source the unit
/// reads 1,035 (`heads::loop_extra`'s tiny band).
pub const COST_TRON: Cost = COST_LOOP;
/// PING-PONG clamping in its shortest legal loop, a turn every 16 samples:
/// the unit reads 480 (PING 256). Under 16 samples a turn (a source
/// shorter than the loop's floor), 567: `heads::loop_extra`.
pub const COST_PING: Cost = Cost(490);
/// SCRUB fading in its shortest loop, an ease in, 283.4 → 479.
pub const COST_SCRUB: Cost = Cost(480);
/// TRANSWAVE steady: two heads, 232.9 → 398. The unit reads WAVE 530
/// (2026-10-22, TAPE COLD bench, rev V at 480 MHz, less the chain's 36, TAPE's 10 and AGE's 30): 455.
pub const COST_WAVE: Cost = Cost(455);
/// TRANSWAVE's level change over `COST_WAVE`: four heads, 432.9 → 743,
/// billed 770 in all. TAPE's `glide_cost` term.
pub const COST_WAVE_LEVEL: Cost = Cost(370);
/// STRETCH CLASSIC either way, a short source's lifted wraps, 442.5. The
/// unit reads MONO 613, POLY 607 and with no PERIOD (`power_of` at every
/// splice, private #771) 612 (2026-10-22, TAPE COLD bench, rev V at 480 MHz, less the chain's 36, TAPE's 10 and AGE's 30): 540.
pub const COST_STRETCH: Cost = Cost(540);
/// STRETCH GRAIN (ADR 0204): four grains of the core's run loop, 84
/// instructions a sample each (`chimera-tools loop-count`, 135 cycles), and the
/// block's windows, level and power reads, 25: 565. The unit reads 1,020
/// with the source's PERIOD and 1,019 with its own (2026-10-22, TAPE COLD bench, rev V at 480 MHz, less the chain's 36, TAPE's 10 and AGE's 30): 945.
pub const COST_STRETCH_GRAIN: Cost = Cost(945);
/// TAPE when it runs (`tape_runs`): the transport, 1.2 → 1.9.
pub const COST_TAPE_RUNS: Cost = Cost(10);
/// AGE when it runs (`age::age_runs`): the wear's loop and block, 15.9 →
/// 25.5.
pub const COST_AGE: Cost = Cost(30);
/// A streamed source on ONE's, LOOP's and TRON's bill: span switching,
/// slot checks, the ports and the block's re-bill (`refresh_bills`, private #596).
/// Measured on the unit (TAPE STREAM bench, 2026-10-18, ADR 0013): LOOP
/// and HIT both +100 a voice over the same eight on RAM sources; the gain's
/// `vdiv.f32` a sample (14 cycles, not pipelined, the ELF's `render_reads`)
/// is gone since, and at rest so is its loop (private #698): 100 − 14, rounded up.
/// The unit (TAPE STREAM, rev V, main 0bb80398) reads LOOP +101 and
/// HIT +94: 101 rounded up to 5 (ADR 0384).
pub const COST_STREAM: Cost = Cost(105);
/// TRANSWAVE's pitch can cross a level (`COST_WAVE_LEVEL`) in a note past
/// this many cents: the hysteresis' 0.35 to 0.715 step, ±6.2 st.
pub const LEVEL_CENTS: f32 = 620.0;

/// `inc`'s clamp: four octaves over a 48 kHz source's own speed, the
/// cursor's bound too.
pub const INC_MAX: f32 = Inc::MAX.get();
/// A note's first samples ramp from 0 (1 ms), so a START inside a waveform
/// never steps.
pub const NOTE_ON_RAMP: u32 = SAMPLE_RATE / 1000;
/// PING-PONG's clamp fade: a head outside new bounds moves inside over 5 ms.
/// A LOOP flip at XFADE 0 takes it too, so a flip never clicks.
pub const CLAMP_FADE_S: f32 = 0.005;
/// ONESHOT's end and TRON's run-out ramp to 0 over 48 samples (1 ms), a
/// smoothstep, landing on the last frame; their note-on ramp is one too.
pub const END_RAMP: u32 = NOTE_ON_RAMP;
/// PING-PONG's turn: the head slows to a stop at an edge over 1 ms and comes
/// back over 1 ms, as a reel does, so the wave has no corner there.
pub const TURN_S: f32 = 0.001;
/// The shortest loop and window: 2 ms of the source, and at least
/// `MIN_LOOP_FRAMES` (or the whole source, if shorter).
pub const MIN_LOOP_S: f32 = 0.002;
/// Four samples' travel at `INC_MAX`: a loop's events come at most one in 4
/// samples, so a pass's arithmetic never runs every sample.
pub const MIN_LOOP_FRAMES: u32 = 4 * INC_MAX as u32;
/// A loop is at least this many output samples of travel at the block's
/// fastest `inc` (`MIN_PASS_SAMPLES · inc` frames): a pass, or a turn,
/// comes at most once in 16 samples, so a pass's events and calls never
/// dominate a block (spec § 2). At `inc` 16 a loop is at least 256 frames.
pub const MIN_PASS_SAMPLES: u32 = 16;
/// SCRUB's tape stops under this speed, frames a sample (loop and finger
/// both), and starts again over twice it: its output is silent while
/// stopped (spec § 2 SCRUB).
pub const STILL: f32 = 1e-3;
/// A mid-note stop or start eases SCRUB's output over 30 ms, smoothstep, so
/// the held value leaves through the DC blocker without a tick.
pub const HUSH_S: f32 = 0.030;
/// SCRUB's aim: POSITION through two one-poles of 20 ms each ahead of
/// DRAG's (ADR 0200, two since ADR 0205). A step of POSITION (a detent, a
/// UI pass's jog, a CC) moves the aim, never the finger's speed at once;
/// two poles of 20 ms delay it as one of 40 ms did and hold a 33 ms UI
/// pass's staircase to under half its swing.
pub const AIM_S: f32 = 0.020;
pub use scrub::{KEY_PLACES, LoopTime, Place, SCRUB_LEN_MAX_S, key_place};
/// The macros' share of the way each block: MODAL's (ADR 0056).
const EASE: f32 = 0.3;
/// TAPE or AGE easing to 0 is 0 under this, so the transport or the wear
/// stops and its bill with it (0.03 cents of wow; hiss at −102 dBFS, the
/// one-pole a wire).
const MACRO_SETTLE: f32 = 1e-3;
/// The block rate the transport runs at: the hardware's, so its rates are
/// constants (`Age` takes 48 kHz too).
const BLOCK_RATE: f32 = (SAMPLE_RATE as usize / BLOCK_SIZE) as f32;

/// Each model's measured worst, either way round (spec § 5): bank 1's
/// table, which the proxy reads without the door.
pub const fn model_cost(m: Way) -> Cost {
    match m {
        Way::One => COST_ONESHOT,
        Way::Loop => COST_LOOP,
        Way::Ping => COST_PING,
        Way::Tron => COST_TRON,
        Way::Scrub => COST_SCRUB,
        Way::Wave => COST_WAVE,
        Way::Stretch => COST_STRETCH,
    }
}

/// STRETCH's worst by its TYPE (ADR 0204): CLASSIC's heads, or GRAIN's
/// four grains.
pub const fn stretch_cost(k: StretchType) -> Cost {
    match k {
        StretchType::Mono | StretchType::Poly => COST_STRETCH,
        StretchType::Grain => COST_STRETCH_GRAIN,
    }
}

/// `model_cost` on a streamed source: WALK forward streams.
pub const fn streamed_cost(m: Way) -> Cost {
    Cost(model_cost(m).0 + COST_STREAM.0)
}

/// The fastest read ratio a streamed note on `p` reaches (slice 1 § 5.5,
/// private #585): `cents` over its key (PITCH, TUNING, the routes' live reach and
/// wow when TAPE runs) and the bend; SLICE NOTE plays at ROOT. MOTION and DRIFT move
/// WALK's loop, never its speed, so they add nothing. A glide's reach is
/// the caller's: it passes the note the glide can start from.
pub fn ratio_max(p: &TapeEngineParams, note: MidiNote, cents: Cents, bend: Cents) -> ReadRatio {
    let root = if params::at_root(p) {
        f32::from(note.get()) * 100.0
    } else {
        p.root
    };
    crate::stream::admit::ratio_max(note, Cents::new(root), cents, bend)
}

/// TAPE runs, and is billed, whenever it can be heard: stored above 0, or
/// routed (AGE's rule, `age::age_runs`). Stored at 0 and unrouted, the
/// transport is bypassed.
pub fn tape_runs(stored: f32, routed: bool) -> bool {
    stored > 0.0 || routed
}

/// The wow's rate at the block rate, turns a tick; each note draws its own
/// within ±`WOW_SPREAD` of it.
const WOW_RATE: f32 = crate::dsp::delay::WOW_HZ / BLOCK_RATE;
/// Each note's wow runs up to 10 % off the transport's (TAPE Task 9 fix
/// round 2), so voices' wows never lock: their phases random-walk note by
/// note, as reels that never quite run at one speed.
pub const WOW_SPREAD: f32 = 0.1;

const _: () = assert!(NOTE_ON_RAMP as usize <= BLOCK_SIZE);
const _: () = assert!(read::MIN_SOURCE_FRAMES == MIN_LOOP_FRAMES);

/// Events one sample handles: a put-off fade's start, then the fade's start
/// and its wrap, then the new pass's fade, which is one pass of an ordinary
/// loop. Only a loop shorter than a sample's step needs more; it takes them
/// the next sample, its head held in reach by the splice's modulo.
const MAX_EVENTS: usize = 4;

/// A retargeted clamp's `hold` (R1) on its samples `out`: each moves to
/// `held` by the ghost's share, `y + (1 − gain)·(held − y)`, where the last
/// sample's gain is `g` and it rises `dg` a sample. A convex mix, so the
/// output never passes `held` or the reads, however often the fade is
/// retargeted (a constant lift on a moving read random-walked to +6.6 dB).
/// It runs after the clamp's loop, not in it, and only while a hold is set:
/// the plain clamp pays nothing for it.
#[inline(always)]
fn hold(out: &mut [f32], held: f32, g: f32, dg: f32) {
    let mut w = 1.0 - g;
    for y in out.iter_mut().rev() {
        *y += w * (held - *y);
        w += dg;
    }
}

#[cfg(feature = "tape")]
impl TapeDeck {
    /// A note's first `NOTE_ON_RAMP` samples ramp from `last` by a
    /// smoothstep, so a START inside a waveform never steps and the ramp has
    /// no corner where it lands: a fast attack is near full scale there (a
    /// linear ramp bent TX BASS 7× its own, private #385). Once a note, out of line;
    /// `TapeDeck`'s, so bank 2's.
    #[cold]
    #[inline(never)]
    fn note_on_ramp(out: &mut [f32; BLOCK_SIZE], last: f32) {
        for (i, y) in out[..NOTE_ON_RAMP as usize].iter_mut().enumerate() {
            let x = i as f32 / NOTE_ON_RAMP as f32;
            *y = last + (*y - last) * (x * x * (3.0 - 2.0 * x));
        }
    }
}

/// Frames a head advances each output sample:
/// `rate / sample_rate · 2^((note·100 + pitch − root) / 1200)`, clamped
/// (`Inc`).
pub fn inc(rate: SourceRate, note: MidiNote, pitch: Cents, root: Cents, sample_rate: u32) -> Inc {
    let oct = clampf(
        (f32::from(note.get()) * 100.0 + pitch.get() - root.get()) / 1_200.0,
        -40.0,
        40.0,
    );
    Inc::new(f32::from(rate) / sample_rate as f32 * exp2(oct))
}

/// POSITION, MOTION, TAPE, AGE and SIZE as the heads play them: eased
/// toward the block's modulated values by `EASE` a block, taken whole at a
/// note's first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Macros {
    pub position: f32,
    pub motion: f32,
    pub tape: f32,
    pub age: f32,
    pub size: f32,
}

impl Macros {
    fn of(p: &TapeEngineParams) -> Self {
        Self {
            position: clampf(p.position, 0.0, 1.0),
            motion: clampf(p.motion, -1.0, 1.0),
            tape: clampf(p.tape, 0.0, 1.0),
            age: clampf(p.age, 0.0, 1.0),
            size: clampf(p.size, 0.0, 1.0),
        }
    }

    fn ease(&mut self, to: &Self) {
        for (x, t) in [
            (&mut self.position, to.position),
            (&mut self.motion, to.motion),
            (&mut self.tape, to.tape),
            (&mut self.age, to.age),
            (&mut self.size, to.size),
        ] {
            *x += EASE * (t - *x);
        }
    }
}

/// What the strip and the tests read of a playing note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Probe {
    /// The first head's frame.
    pub head: u32,
    /// The second head's, while one plays.
    pub other: Option<u32>,
    /// The second head's share of the fade.
    pub gain: f32,
    /// TRANSWAVE's `log2 N`.
    pub level: u8,
    /// TRANSWAVE's level change this block: the level it fades from (four
    /// heads read).
    pub from: Option<u8>,
}

/// What the strip reads of a Part's newest note (spec § 3): the first
/// head's frame in the low word, the second's in the high, `u32::MAX` for
/// none. TRANSWAVE's are frames of its table, and TRON's second is where
/// its tape runs out. The audio stores it once a block (`instrument::HEADS`).
/// The word is private: built by `new`, read by `head` and `second`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heads(u64);

impl Heads {
    /// No note: nothing drawn.
    pub const NONE: Heads = Heads(u64::MAX);

    /// The word, for `PartHeads` to store and load.
    pub(crate) const fn from_raw(w: u64) -> Heads {
        Heads(w)
    }

    pub(crate) const fn raw(self) -> u64 {
        self.0
    }

    pub fn new(head: u32, second: Option<u32>) -> Heads {
        Heads(u64::from(head) | u64::from(second.unwrap_or(u32::MAX)) << 32)
    }

    pub fn head(self) -> Option<u32> {
        Some(self.0 as u32).filter(|&h| h != u32::MAX)
    }

    pub fn second(self) -> Option<u32> {
        Some((self.0 >> 32) as u32).filter(|&h| h != u32::MAX)
    }
}

/// What a wrap or a turn reads from the block's params: END (in the next
/// pass's frame: `1 − END` mirrored) and XFADE latch there.
#[derive(Clone, Copy)]
struct AtWrap<'a> {
    end: f32,
    xfade: f32,
    frames: u32,
    rate: SourceRate,
    /// The source: a retargeted fade reads what it plays (`fade_from`).
    v: &'a SourceView<'a>,
    /// What a fade's second head reads (`Reads::second`).
    v1: &'a SourceView<'a>,
}

/// A pass's bounds put off to a later event, with its frame and its
/// window's start in that frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Next {
    b: Bounds,
    rev: bool,
    ws: u32,
}

/// A voice's strip of tape: its transport, its draws and its wear's, which
/// run on from note to note (spec § 2 TAPE), so its wow's phase
/// random-walks apart from the other voices'.
#[derive(Clone, Copy)]
pub struct Strip {
    wow: Transport,
    rng: u32,
    age: Age,
    warble: Warble,
}

/// A source's row as a block reads it: held whole, or streamed (its
/// descriptor, read once).
#[cfg(feature = "tape")]
enum Row<'v> {
    Whole(SourceView<'v>),
    Streamed(&'v [u8], Descriptor),
}

/// A deck's note: none, one waiting on its moving source, or sounding,
/// its row read whole or streamed through the voice's ring. One flat tag
/// (a byte): bank 1 reads `streams` and `is_active` off it every block.
#[cfg(feature = "tape")]
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
enum Note {
    Idle,
    /// A note-on whose source a closed gate moves: silent, it starts
    /// (`note_on`) on the first block its row reads (spec § 4), catching
    /// up the blocks it waited on (private #595).
    Gated {
        waited: u32,
    },
    /// Sounding from its row, held whole.
    Ram,
    /// Sounding through the cursor.
    Streamed(Stream),
    /// A streamed note ended this block: the block's end stops its cursor
    /// (`end_stream`), with a port or without.
    Ending(Stream),
}

#[cfg(feature = "tape")]
impl Note {
    /// A note sounds or waits on its source; one that ended this block
    /// (`Ending`) does not. The one meaning the deck and bank 1's proxy
    /// both read, inlined into each.
    #[inline(always)]
    fn is_active(&self) -> bool {
        matches!(self, Note::Gated { .. } | Note::Ram | Note::Streamed(_))
    }
}

/// A streamed note's own: its rate, and the fastest step a sample its
/// cursor plans for (`inc_max`).
#[cfg(feature = "tape")]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stream {
    rate: SourceRate,
    inc_cap: Inc,
    /// The fade in play started before its second head's reads landed: it
    /// reads silence to its end (`Reads::mute_second`).
    mute: bool,
}

/// TRON's tape: none with TRON off, so no run-out can be counted then;
/// rolling with its output samples left; or run out, the note falling. One
/// word: its states are built only by these, read only by `state`.
#[cfg(feature = "tape")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tape(u32);

#[cfg(feature = "tape")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TapeState {
    Off,
    Rolling(u32),
    Out,
}

#[cfg(feature = "tape")]
impl Tape {
    const OFF: Tape = Tape(u32::MAX);
    const OUT: Tape = Tape(0);

    /// `left` output samples, at least one and short of `OFF`'s word.
    fn rolling(left: u32) -> Tape {
        Tape(left.clamp(1, u32::MAX - 1))
    }

    /// `samples` output samples on: `None` if it ran out by then.
    fn after(self, samples: u32) -> Option<Tape> {
        match self.state() {
            TapeState::Rolling(left) if left <= samples => None,
            TapeState::Rolling(left) => Some(Tape::rolling(left - samples)),
            TapeState::Off | TapeState::Out => Some(self),
        }
    }

    fn state(self) -> TapeState {
        match self.0 {
            u32::MAX => TapeState::Off,
            0 => TapeState::Out,
            n => TapeState::Rolling(n),
        }
    }
}

/// How a TRON note plays its window: as its DIRECTION does (around a
/// loop), or once through round again, forward or flipped on REVERSE.
#[cfg(feature = "tape")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Round {
    No,
    Window,
    Reversed,
}

/// The machine a note plays, and what only it keeps. STRETCH's grains are
/// the largest; the deck holds one state in place, no heap, its size held
/// under 1 KB (`proxy`).
#[cfg(feature = "tape")]
#[derive(Clone, Copy)]
#[expect(
    clippy::large_enum_variant,
    reason = "one machine per voice, built in place: boxing needs a heap"
)]
enum MachineState {
    One(Once),
    Loop,
    Ping(PingPass),
    Scrub(Scrub),
    Stretch(stretch::Note),
    Wave(Wave),
}

/// ONE's note: the window's end in the head's frame.
#[cfg(feature = "tape")]
#[derive(Clone, Copy)]
struct Once {
    end: u32,
}

/// PING-PONG's: its clamp in progress and its turn; `inc`'s reciprocal at
/// the block's end, a turn's longest half (samples), the clamp's step a
/// sample, and the distance (frames) a head outside covers in one clamp.
#[cfg(feature = "tape")]
#[derive(Clone, Copy)]
struct PingPass {
    ghost: Option<Ghost>,
    turning: Option<Turn>,
    inv_v: f32,
    turn_len: u16,
    clamp_dg: f32,
    reach: f32,
}

/// SCRUB's finger's move a sample, or its change a sample: signed 32.32
/// frames. The run's loop adds it to the heads' `u64` steps wrapping
/// (`wrapping`, two's complement), so it is stored signed and read signed.
#[cfg(feature = "tape")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
struct FingerStep(i64);

#[cfg(feature = "tape")]
impl FingerStep {
    /// The run loop's bits.
    #[inline(always)]
    fn wrapping(self) -> u64 {
        self.0 as u64
    }

    /// From the run loop's bits.
    #[inline(always)]
    fn of_wrapping(x: u64) -> FingerStep {
        FingerStep(x as i64)
    }
}

/// SCRUB's: the finger's move each sample (wrapping) and its change a
/// sample, which ramps across the block as `inc` does; the tape stopped,
/// the output's share (linear before its smoothstep) and its move a block
/// (`HUSH_S`); the loop's speed in frames a sample at the last block's
/// end, signed, and DRAG's one-pole share a block.
#[cfg(feature = "tape")]
#[derive(Clone, Copy)]
struct Scrub {
    df: FingerStep,
    ddf: FingerStep,
    stopped: bool,
    hush: f32,
    hush_step: f32,
    speed: f32,
    pull: f32,
    /// Where the finger heads: POSITION through two one-poles of `AIM_S`
    /// (`lead`, then `aim`), `aim_pull` a block each, so the finger's
    /// speed never steps when POSITION does (a detent, a UI pass, a CC).
    lead: Pos,
    aim: Pos,
    aim_pull: f32,
    /// KEY POSITION's place, which FINGER is added to, so the finger
    /// starts at the key's place (FINGER 0) and moves from it; `None` at
    /// KEY PITCH, where FINGER alone places it.
    key: Option<Place>,
}

#[cfg(feature = "tape")]
pub struct TapeDeck {
    /// The source a note plays, latched at note-on (ADR 0087): never
    /// re-resolved, its row read each block.
    src: Option<SourceId>,
    state: Note,
    /// The machine and its own state, and whether FADE holds, latched at
    /// note-on.
    machine: MachineState,
    hold: bool,
    /// The head, and the head a fade reads into, each in its frame `u`:
    /// mirrored, the source is read at `off − u`, else at `u` (`off + u`
    /// in SCRUB). They differ only while a flip fades (LOOP's END moved
    /// across START), the second head's `off` then its own frame's.
    heads: [Head; 2],
    /// LOOP reversed: the source's last frame. ONESHOT and TRON reversed:
    /// `lo + hi − 1` of the window. PING-PONG down: `ls + le`. SCRUB: the
    /// finger, plus the source's length when mirrored.
    off: Pos,
    /// The source's frames, latched at note-on.
    n: u32,
    /// `inc` at the block's end, and a clamp's length (samples): a LOOP
    /// flip's fade and PING-PONG's clamp take it.
    v: f32,
    clamp_len: u32,
    /// Events handled: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    events: u32,
    /// Frames a sample, ramped across the block.
    inc: Ramp,
    mac: Macros,
    /// The note's first block is to come: the macros are taken whole.
    first: bool,
    /// DRIFT's place: it steps at each note-on and wanders from note to
    /// note (`drift::step`), at rest with DRIFT off.
    drift: DriftPlace,
    /// DRIFT's draws, this voice's own: seeded, so a render repeats.
    drift_rng: DriftRng,
    /// TRON's tape, latched at note-on, and whether its window comes round.
    tape: Tape,
    round: Round,
    /// The window's start, latched at note-on, in the first head's frame
    /// (a flip's latches at its wrap).
    ws: u32,
    /// The pass in play.
    bounds: Bounds,
    /// The shortest loop this block, frames: `heads::shortest` at its
    /// fastest head; the window's end this block, kept that far past its
    /// start.
    min_len: u32,
    we: u32,
    /// The head has yet to reach its first event: nothing is in play, so
    /// the first pass's bounds follow `next` each block.
    runup: bool,
    /// The next pass's bounds, worked out once a block from its params, in
    /// its frame (mirrored: LOOP with END before START) from its window's
    /// start; latched where its fade was put off.
    next: Bounds,
    next_rev: bool,
    next_ws: u32,
    pending: Option<Next>,
    /// A flip's fade in progress: the window's start in the frame it fades
    /// into, latched at the wrap.
    fade_ws: u32,
    /// START, latched at note-on: END before it plays reversed.
    start: f32,
    /// The release's gain and its fall a sample (1 until key up), and
    /// FADE's fall: TRON's, and WALK's but at HOLD.
    rel: f32,
    rel_k: f32,
    fade_k: f32,
    /// The DRAG it and SCRUB's pull are worked out for.
    drag: f32,
    /// `params::at_root` at note-on: ONE under SLICE NOTE, the note picks
    /// the slice and plays at ROOT. The deck's one SLICE NOTE test.
    at_root: bool,
    fade: Option<Fade>,
    /// The first head's frame at which the next fade, wrap or turn is
    /// handled.
    event: u32,
    /// The second head's share, last sample.
    gain: f32,
    /// The note-on ramp is to come.
    ramp: bool,
    /// The last sample out: a note-on ramps from it, so a retrigger never
    /// steps.
    last: f32,
    note: MidiNote,
    /// PIT's PITCH and FINE with their routes.
    pitch: Cents,
    /// A glide steal's ratio, gliding to 1.
    slide: Glide,
    /// ROOT, latched at note-on.
    root: Cents,
    /// TAPE: this voice's transport, run once a block, at its own rates
    /// at depth 1; its speed deviation this block, cents.
    wow: Transport,
    tap: Tap,
    /// The voice's own draws: each note's wow rate.
    rng: u32,
    cents: Cents,
    /// AGE: this voice's wear.
    age: Age,
    /// WOW, latched at note-on, and WARBLE's draws, this voice's own.
    wow_kind: Wow,
    warble: Warble,
    /// The transport is skipped: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    no_transport: bool,
    /// A streamed note's cursor (slice 1 § 7.3): its `Note::Streamed`
    /// plays through it.
    cursor: Cursor,
    /// A LOOP wrap moved the head this block: the cursor starts there.
    jumped: bool,
    /// The voice fades out before a wrap no head holds. It outlives its
    /// note, as it always has: the next streamed note's first block may
    /// duck back in.
    ducked: bool,
    /// Streamed views check every tap: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    strict: bool,
}

#[cfg(all(test, feature = "tape"))]
mod tests {
    use super::*;

    /// `idle_machine` and `tape_machine` name the same path, all seven.
    #[test]
    fn each_machine_state_names_its_machine() {
        let mut d = TapeDeck::idle();
        for m in Way::ALL {
            d.machine = TapeDeck::idle_machine(m);
            d.round = if m == Way::Tron {
                Round::Window
            } else {
                Round::No
            };
            assert_eq!(d.tape_machine(), m);
        }
    }
}
