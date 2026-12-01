// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::mem::MaybeUninit;

use chimera_hal::MidiNote;

use super::age::Age;
use super::drift::{DriftRng, Place as DriftPlace};
use super::heads::{Bounds, Ghost, Head, Turn};
use super::read::{Descriptor, Pos, SourceView};
use super::warble::Warble;
use super::wave::Wave;
use crate::dsp::delay::{Tap, Transport};
use crate::dsp::ease::Ramp;
use crate::dsp::glide::Glide;
use crate::project::SourceId;
use crate::source_table::GateView;
use crate::stream::cursor::Cursor;
use crate::stream::units::{Cents, Inc};

use super::{
    BLOCK_RATE, FingerStep, MIN_LOOP_FRAMES, MachineState, Macros, Note, Once, PingPass, Round,
    Row, Scrub, Stream, Strip, Tape, TapeDeck, Way, Wow, stretch,
};

impl TapeDeck {
    pub(super) fn idle() -> TapeDeck {
        TapeDeck {
            src: None,
            state: Note::Idle,
            machine: MachineState::Loop,
            hold: false,
            heads: [Head::default(); 2],
            off: Pos(0),
            n: 2,
            v: 1.0,
            clamp_len: 240,
            #[cfg(any(test, feature = "test-support"))]
            events: 0,
            inc: Ramp::default(),
            mac: Macros {
                position: 0.0,
                motion: 0.0,
                tape: 0.0,
                age: 0.0,
                size: 1.0,
            },
            first: false,
            drift: DriftPlace::ZERO,
            drift_rng: DriftRng::IDLE,
            tape: Tape::OFF,
            round: Round::No,
            ws: 0,
            bounds: Bounds::plain(0, 1),
            min_len: MIN_LOOP_FRAMES,
            we: 1,
            runup: false,
            next: Bounds::plain(0, 1),
            next_rev: false,
            next_ws: 0,
            pending: None,
            fade_ws: 0,
            start: 0.0,
            rel: 1.0,
            rel_k: 1.0,
            fade_k: 1.0,
            drag: 0.0,
            at_root: false,
            fade: None,
            event: 0,
            gain: 0.0,
            ramp: false,
            last: 0.0,
            note: MidiNote::clamped(60),
            pitch: Cents::ZERO,
            slide: Glide::new(1.0, 1.0),
            root: Cents::new(6_000.0),
            wow: Transport::new(),
            tap: Tap::speed_cents(1.0, BLOCK_RATE),
            rng: 0x510E_527F,
            cents: Cents::ZERO,
            age: Age::new(),
            wow_kind: Wow::Capstan,
            warble: Warble::new(),
            #[cfg(any(test, feature = "test-support"))]
            no_transport: false,
            cursor: Cursor::new(),
            jumped: false,
            ducked: false,
            #[cfg(any(test, feature = "test-support"))]
            strict: false,
        }
    }

    pub fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        slot.write(Self::idle())
    }

    /// Each voice's own strip of tape: its transport's phases and its
    /// hiss and dropouts, from `s` (the voice's index).
    pub fn seed(&mut self, s: u32) {
        self.wow = Transport::seeded(s);
        self.rng = (s.wrapping_mul(0x9E37_79B9) ^ 0x510E_527F) | 1;
        self.drift_rng = DriftRng::seed(s);
        self.age.seed(s);
        self.warble.seed(s);
    }

    /// The strip a rebuilt slot keeps (`restore`).
    pub fn strip(&self) -> Strip {
        Strip {
            wow: self.wow,
            rng: self.rng,
            age: self.age,
            warble: self.warble,
        }
    }

    /// A fresh engine on the voice's own strip of tape, as it last ran.
    pub fn restore(&mut self, s: Strip) {
        (self.wow, self.rng, self.age, self.warble) = (s.wow, s.rng, s.age, s.warble);
        // `trigger`'s hold does this too, before any note plays; a rebuilt
        // slot never carries the last note's wear on its own.
        self.age.hold();
    }

    /// The source the next `start` plays.
    pub fn latch(&mut self, id: SourceId) {
        self.src = Some(id);
    }

    /// No source: the next `start` plays nothing.
    pub fn unlatch(&mut self) {
        self.src = None;
    }

    /// The source latched.
    pub fn source(&self) -> Option<SourceId> {
        self.src
    }

    /// A streamed note owns its voice's ring, from its start to its end.
    pub fn streams(&self) -> bool {
        matches!(self.state, Note::Streamed(_))
    }

    /// The streamed note's own, to the block's end once it ended.
    pub(super) fn stream(&self) -> Option<&Stream> {
        match &self.state {
            Note::Streamed(s) | Note::Ending(s) => Some(s),
            _ => None,
        }
    }

    fn stream_mut(&mut self) -> Option<&mut Stream> {
        match &mut self.state {
            Note::Streamed(s) | Note::Ending(s) => Some(s),
            _ => None,
        }
    }

    /// The note reads through the cursor this block.
    pub(super) fn fed(&self) -> bool {
        self.stream().is_some()
    }

    /// The fastest step a sample: `Inc::MAX`, or a streamed note's cap.
    pub(super) fn inc_cap(&self) -> Inc {
        self.stream().map_or(Inc::MAX, |s| s.inc_cap)
    }

    pub(super) fn set_cap(&mut self, c: Inc) {
        let s = self.stream_mut();
        debug_assert!(s.is_some(), "a cap off a stream");
        if let Some(s) = s {
            s.inc_cap = c;
        }
    }

    pub(super) fn set_mute(&mut self, m: bool) {
        let s = self.stream_mut();
        debug_assert!(s.is_some(), "a mute off a stream");
        if let Some(s) = s {
            s.mute = m;
        }
    }

    /// Path `m` before its note-on sets it up.
    pub(super) fn idle_machine(m: Way) -> MachineState {
        let once = Once { end: 1 };
        match m {
            Way::One => MachineState::One(once),
            Way::Loop => MachineState::Loop,
            Way::Ping => MachineState::Ping(PingPass {
                ghost: None,
                turning: None,
                inv_v: 1.0,
                turn_len: 48,
                clamp_dg: 1.0 / 240.0,
                reach: 241.0,
            }),
            // TRON goes round its window until the tape runs out.
            Way::Tron => MachineState::Loop,
            Way::Scrub => MachineState::Scrub(Scrub {
                df: FingerStep(0),
                ddf: FingerStep(0),
                stopped: false,
                hush: 1.0,
                hush_step: 1.0,
                speed: 0.0,
                pull: 1.0,
                lead: Pos(0),
                aim: Pos(0),
                aim_pull: 1.0,
                key: None,
            }),
            Way::Stretch => MachineState::Stretch(stretch::IDLE),
            Way::Wave => MachineState::Wave(Wave::IDLE),
        }
    }

    /// The path latched at the last note-on.
    pub(super) fn tape_machine(&self) -> Way {
        match self.machine {
            MachineState::One(_) => Way::One,
            MachineState::Loop if self.round != Round::No => Way::Tron,
            MachineState::Loop => Way::Loop,
            MachineState::Ping(_) => Way::Ping,
            MachineState::Scrub(_) => Way::Scrub,
            MachineState::Stretch(_) => Way::Stretch,
            MachineState::Wave(_) => Way::Wave,
        }
    }

    pub(super) fn once_state(&self) -> Option<&Once> {
        match &self.machine {
            MachineState::One(o) => Some(o),
            _ => None,
        }
    }

    pub(super) fn pp(&self) -> Option<&PingPass> {
        match &self.machine {
            MachineState::Ping(pp) => Some(pp),
            _ => None,
        }
    }

    pub(super) fn pp_mut(&mut self) -> Option<&mut PingPass> {
        match &mut self.machine {
            MachineState::Ping(pp) => Some(pp),
            _ => None,
        }
    }

    /// PING-PONG's clamp in progress.
    pub(super) fn ghost(&self) -> Option<Ghost> {
        self.pp().and_then(|pp| pp.ghost)
    }

    pub(super) fn set_ghost(&mut self, g: Option<Ghost>) {
        let pp = self.pp_mut();
        debug_assert!(pp.is_some(), "a clamp off PING-PONG");
        if let Some(pp) = pp {
            pp.ghost = g;
        }
    }

    /// PING-PONG's turn in progress.
    pub(super) fn turning(&self) -> Option<Turn> {
        self.pp().and_then(|pp| pp.turning)
    }

    pub(super) fn set_turning(&mut self, t: Option<Turn>) {
        let pp = self.pp_mut();
        debug_assert!(pp.is_some(), "a turn off PING-PONG");
        if let Some(pp) = pp {
            pp.turning = t;
        }
    }

    pub(super) fn scrub(&self) -> Option<&Scrub> {
        match &self.machine {
            MachineState::Scrub(sc) => Some(sc),
            _ => None,
        }
    }

    pub(super) fn scrub_mut(&mut self) -> Option<&mut Scrub> {
        match &mut self.machine {
            MachineState::Scrub(sc) => Some(sc),
            _ => None,
        }
    }

    /// SCRUB's finger's move a sample and its change; 0 off SCRUB.
    pub(super) fn finger(&self) -> (u64, u64) {
        self.scrub()
            .map_or((0, 0), |sc| (sc.df.wrapping(), sc.ddf.wrapping()))
    }

    pub(super) fn set_df(&mut self, df: u64) {
        let sc = self.scrub_mut();
        debug_assert!(sc.is_some(), "a finger off SCRUB");
        if let Some(sc) = sc {
            sc.df = FingerStep::of_wrapping(df);
        }
    }

    /// The note is over: a streamed one's cursor stops at the block's end.
    pub(super) fn end(&mut self) {
        self.state = match self.state {
            Note::Streamed(s) | Note::Ending(s) => Note::Ending(s),
            _ => Note::Idle,
        };
    }

    /// The latched source's row this block, its descriptor read once:
    /// `None` with none latched, its row empty or moving, or a descriptor
    /// that doesn't read.
    pub(super) fn row_of<'v>(&self, src: &'v GateView<'_>) -> Option<Row<'v>> {
        let held = src.bytes(self.src?)?;
        let d = Descriptor::from_bytes(held)?;
        if d.is_streamed() {
            Some(Row::Streamed(held, d))
        } else {
            SourceView::of(held, d).map(Row::Whole)
        }
    }
}
