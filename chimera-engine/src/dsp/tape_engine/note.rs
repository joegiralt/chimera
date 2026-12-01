// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::{BLOCK_SIZE, MidiNote};

use super::heads::{
    Bounds, Dir, Head, Sizing, Window, at, min_frames, shortest, window_end_min, window_start,
};
use super::oneshot::slice_bounds;
use super::read::{Pos, SourceView};
use super::wave::Wave;
use crate::dsp::algo::math::{clampf, exp2};
use crate::dsp::glide::Glide;
use crate::dsp::xorshift32;
use crate::stream::units::Cents;

use super::{
    AIM_S, CLAMP_FADE_S, Direction, HUSH_S, INC_MAX, KeyMode, LoopTime, MachineState, Macros, Note,
    Once, PingPass, Place, Round, Scrub, StretchType, TURN_S, Tape, TapeDeck, TapeEngineParams,
    TapeMachine, TapeModel, TapeState, WOW_RATE, WOW_SPREAD, Way, drag_s, drift, inc, key_place,
    loop_len, params, stretch, tron, wave,
};

/// SCRUB's pull a block at DRAG `drag`: the finger's one-pole.
fn pull(drag: f32, sample_rate: u32) -> f32 {
    1.0 - libm::expf(-(BLOCK_SIZE as f32) / (drag_s(drag) * sample_rate as f32))
}

impl TapeDeck {
    /// MODEL, START, ROOT, WOW and SLICE latch here, DRAG starts here; the head starts
    /// at START, heading for END (spec § 2 Machines).
    pub fn note_on(
        &mut self,
        note: u8,
        p: &TapeEngineParams,
        v: &SourceView<'_>,
        sample_rate: u32,
    ) {
        let note = MidiNote::clamped(note);
        let (frames, rate) = (v.frames(), v.desc().rate());
        self.state = Note::Ram;
        self.at_root = params::plays_at_root(p);
        self.hold = params::hold(p);
        self.note = note;
        self.root = Cents::new(p.root);
        self.slide = Glide::new(1.0, 1.0);
        self.inc.hold();
        // This note's wow rate, ±`WOW_SPREAD`: one draw, the phase runs on.
        let d = xorshift32(&mut self.rng) as i32 as f32 * (WOW_SPREAD / crate::dsp::TWO_POW_31);
        self.tap.set_wow_rate(WOW_RATE * (1.0 + d));
        self.mac = Macros::of(p);
        self.first = true;
        self.drift = drift::step(self.drift, p.drift, &mut self.drift_rng);
        // TRON: around a loop the tape runs out at 8 s; once through at
        // LENGTH's, 0.25 to 8 s whatever the strip, its window round again
        // until then (ADR 0203).
        self.round = match (p.way(), p.direction) {
            (Way::Tron, Direction::Reverse) => Round::Reversed,
            (Way::Tron, _) => Round::Window,
            _ => Round::No,
        };
        let tape = if self.round == Round::No {
            tron::TapeSeconds::MAX
        } else {
            tron::TapeSeconds::of_length(p.size)
        };
        self.tape = if p.tron_on() {
            Tape::rolling(tape.samples(sample_rate))
        } else {
            Tape::OFF
        };
        self.n = frames;
        self.clamp_len = libm::roundf(CLAMP_FADE_S * sample_rate as f32).max(1.0) as u32;
        self.machine = match Self::idle_machine(p.way()) {
            MachineState::Ping(pp) => MachineState::Ping(PingPass {
                turn_len: clampf(libm::roundf(TURN_S * sample_rate as f32), 2.0, 1_000.0) as u16,
                clamp_dg: 1.0 / self.clamp_len as f32,
                ..pp
            }),
            MachineState::Scrub(sc) => MachineState::Scrub(Scrub {
                hush_step: BLOCK_SIZE as f32 / (HUSH_S * sample_rate as f32),
                pull: pull(p.drag, sample_rate),
                aim_pull: 1.0 - libm::expf(-(BLOCK_SIZE as f32) / (AIM_S * sample_rate as f32)),
                key: Self::keys_place(p).then(|| key_place(note)),
                ..sc
            }),
            m => m,
        };
        self.ramp = true;
        self.wow_kind = p.wow;
        self.age.set_band(rate.get());
        self.start = self.played(p).0;
        (self.rel, self.rel_k) = (1.0, 1.0);
        (self.drag, self.fade_k) = (p.drag, tron::release_k(p.drag, sample_rate));
        if self.one() {
            self.once_on(note, p, v, sample_rate);
            return;
        }
        if self.model() == TapeModel::Transwave {
            self.machine = MachineState::Wave(Wave::on(
                v,
                wave::cycles(note.get(), self.pitch.get(), sample_rate),
            ));
            return;
        }
        if self.model() == TapeModel::Stretch {
            let i = inc(rate, note, self.pitch, self.root, sample_rate).get();
            // GRAIN's voice draw; CLASSIC takes none, so its notes are as
            // they always were.
            let seed = if p.kind == StretchType::Grain {
                xorshift32(&mut self.rng)
            } else {
                0
            };
            self.machine =
                MachineState::Stretch(stretch::Note::on(p, v, i, (&self.mac, seed), sample_rate));
            return;
        }
        let rev = self.reversed(self.played(p).1);
        let (start, end) = self.window(p, rev);
        self.ws = window_start(start, v.file_frames());
        // The first pass's floor, at the note's own `inc` (SCRUB: its loop's
        // vari-speed).
        let mut fast = inc(rate, note, self.pitch, self.root, sample_rate).get();
        if self.model() == TapeModel::Scrub {
            // KEY POSITION plays at ROOT.
            let i = inc(
                rate,
                note,
                Cents::new(self.pitch.get() + self.tune().get()),
                self.root,
                sample_rate,
            );
            fast = (2.0 * libm::fabsf(clampf(p.motion, -1.0, 1.0)) * i.get()).min(INC_MAX);
        }
        self.min_len = shortest(rate, fast);
        let we = window_end_min(self.ws, end, frames, self.min_len);
        self.we = we;
        let xfade = if self.ping() { 0.0 } else { p.xfade };
        self.set_mirror(false);
        self.off = Pos(0);
        let mut start_at = self.ws;
        match self.model() {
            TapeModel::Scrub => {
                self.bounds = Bounds::of_min(
                    0,
                    we - self.ws,
                    Sizing {
                        size: LoopTime::of_length(self.mac.size).share_of(we - self.ws, rate),
                        place: 0.0,
                        xfade,
                    },
                    rate,
                    self.min_len,
                );
                self.off = self.finger_target(self.finger_place(p.position), we);
                start_at = 0;
                if p.motion < 0.0 {
                    self.set_mirror(true);
                    self.bounds = self.bounds.mirror(frames);
                    self.off = self.off + at(frames);
                    start_at = self.bounds.ls();
                }
            }
            _ => {
                self.bounds = Bounds::of_min(
                    self.ws,
                    we,
                    Sizing {
                        size: self.loop_size(),
                        place: drift::place(self.mac.position, self.drift),
                        xfade,
                    },
                    rate,
                    self.min_len,
                );
                if self.round != Round::No {
                    // TRON's strip starts at POSITION and DRIFT's place.
                    let w = Window {
                        lo: self.ws,
                        hi: we,
                        dir: Dir::Fwd,
                    };
                    start_at = drift::from(w, drift::place(p.position, self.drift), self.min_len);
                }
                if self.lp() && rev {
                    self.set_mirror(true);
                    self.off = at(frames - 1);
                }
            }
        }
        let m = self.mirror();
        self.heads = [Head {
            pos: at(start_at),
            mirror: m,
        }; 2];
        self.next = self.bounds;
        (self.next_rev, self.next_ws) = (m, self.ws);
        self.pending = None;
        self.fade = None;
        self.gain = 0.0;
        self.event = self.bounds.fade_at();
        self.runup = true;
    }

    /// WALK in MODE ONE, LOOP or PING: the paths the old machines took.
    pub(super) fn one(&self) -> bool {
        matches!(self.machine, MachineState::One(_))
    }

    pub(super) fn lp(&self) -> bool {
        matches!(self.machine, MachineState::Loop)
    }

    pub(super) fn ping(&self) -> bool {
        matches!(self.machine, MachineState::Ping(_))
    }

    /// DRAG, turned under the note: FADE's release for the key still to
    /// come up, and SCRUB's pull. A settled one costs a compare.
    pub(super) fn follow_drag(&mut self, params: &TapeEngineParams, sample_rate: u32) {
        if params.drag.to_bits() != self.drag.to_bits() {
            self.turn_drag(params.drag, sample_rate);
        }
    }

    /// Out of line, for size: a block where the knob turned comes here.
    #[inline(never)]
    #[optimize(size)]
    fn turn_drag(&mut self, drag: f32, sample_rate: u32) {
        (self.drag, self.fade_k) = (drag, tron::release_k(drag, sample_rate));
        if let Some(sc) = self.scrub_mut() {
            sc.pull = pull(drag, sample_rate);
        }
    }

    /// TRON on at the last note-on.
    fn tron(&self) -> bool {
        self.tape.state() != TapeState::Off
    }

    /// LOOP plays its next pass reversed: END, as played, before the START
    /// latched at note-on (private #369).
    pub(super) fn reversed(&self, end: f32) -> bool {
        // Streamed, forward only (slice 1 § 2.3): END turned before START
        // mid-note never flips it.
        self.lp() && !self.fed() && Dir::of(self.start, end) == Dir::Rev
    }

    /// START and END as played: TRON on REVERSE swaps them, so it plays as
    /// FORWARD with END before START (ADR 0203).
    pub(super) fn played(&self, p: &TapeEngineParams) -> (f32, f32) {
        if self.round == Round::Reversed {
            (p.end, p.start)
        } else {
            (p.start, p.end)
        }
    }

    /// The loop's SIZE: LENGTH's, but TRON's whole window.
    pub(super) fn loop_size(&self) -> f32 {
        if self.round == Round::No {
            self.mac.size
        } else {
            1.0
        }
    }

    /// START and END as the model plays them. Reversed (`rev`), LOOP's
    /// window is mirrored, so START is its start in the mirrored frame
    /// (`1 − START`), as REVERSE's was. PING-PONG and SCRUB take the sorted
    /// window.
    pub(super) fn window(&self, p: &TapeEngineParams, rev: bool) -> (f32, f32) {
        if !self.tape_machine().ordered() {
            (p.start.min(p.end), p.start.max(p.end))
        } else {
            let (start, end) = self.played(p);
            if rev {
                (1.0 - start, 1.0 - end)
            } else {
                (start, end)
            }
        }
    }

    /// The first head's frame.
    pub(super) fn mirror(&self) -> bool {
        self.heads[0].mirror
    }

    /// Both heads in one frame.
    pub(super) fn set_mirror(&mut self, m: bool) {
        self.heads[0].mirror = m;
        self.heads[1].mirror = m;
    }

    /// A flip fades: the second head plays the other way.
    pub(super) fn flipping(&self) -> bool {
        self.fade.is_some() && self.heads[1].mirror != self.heads[0].mirror
    }

    /// ONE's note: one head from START toward END in the window's slice,
    /// at least 2 ms (`min_frames`) on END's side but at the source's edge,
    /// mirrored about it when END is before START.
    pub(super) fn once_on(
        &mut self,
        note: MidiNote,
        p: &TapeEngineParams,
        v: &SourceView<'_>,
        sample_rate: u32,
    ) {
        let (frames, rate) = (v.frames(), v.desc().rate());
        let floor = min_frames(rate);
        let mut w = Window::of(p.start, p.end, frames, floor);
        if p.direction == Direction::Reverse {
            w.dir = w.dir.flip();
        }
        w = slice_bounds(w, p.slice_in_play(), note.get());
        // POSITION and DRIFT move where it starts, counted the way it plays.
        let from = drift::from(w, drift::place(p.position, self.drift), floor);
        // LENGTH is how much of the rest plays (LOOP's law).
        let end = (from + loop_len(p.size, w.hi - from, rate)).min(w.hi);
        let rev = w.dir == Dir::Rev;
        self.off = if rev { at(w.lo + w.hi - 1) } else { Pos(0) };
        self.heads = [Head {
            pos: at(from),
            mirror: rev,
        }; 2];
        self.machine = MachineState::One(Once { end });
        (self.rel, self.rel_k) = (1.0, 1.0);
        (self.drag, self.fade_k) = (p.drag, tron::release_k(p.drag, sample_rate));
        self.fade = None;
        self.pending = None;
        self.gain = 0.0;
    }

    /// SCRUB's KEY places the finger: SCRUB at KEY POSITION.
    fn keys_place(p: &TapeEngineParams) -> bool {
        p.machine == TapeMachine::Scrub && p.key == KeyMode::Position
    }

    /// The finger's place for FINGER `finger`: the key's place plus it
    /// at KEY POSITION, FINGER's alone at KEY PITCH.
    pub(super) fn finger_place(&self, finger: f32) -> Place {
        match self.scrub().and_then(|sc| sc.key) {
            Some(k) => k.plus(finger),
            None => Place::new(finger),
        }
    }

    /// SCRUB's finger at `place`, in a window ending at `we`: where the
    /// loop behind it fits in the window.
    pub(super) fn finger_target(&self, place: Place, we: u32) -> Pos {
        let room = (we - self.ws).saturating_sub(self.bounds.frames());
        Pos::from_f32(self.ws as f32 + place.get() * room as f32)
    }

    /// `note_on` on a sounding engine (STEAL GLIDE, ADR 0065): the heads
    /// play on, and `inc` glides from the pitch it sounds to `note`'s. On an
    /// idle engine, a plain `note_on`.
    pub fn glide_on(
        &mut self,
        note: u8,
        p: &TapeEngineParams,
        v: &SourceView<'_>,
        (sample_rate, tau): (u32, f32),
    ) {
        if self.is_active() {
            self.glide_to(note, (sample_rate, tau));
        } else {
            self.note_on(note, p, v, sample_rate);
        }
    }

    /// `inc` glides to `note`'s from the pitch it sounds, a one-pole of
    /// `tau` seconds in log pitch. Idle, or on `note`, nothing moves.
    /// Gated, the note it starts on moves (its `note_on` drops the glide).
    pub fn glide_to(&mut self, note: u8, (_sample_rate, tau): (u32, f32)) {
        let note = MidiNote::clamped(note);
        if !self.is_active() || note == self.note {
            return;
        }
        // SLICE NOTE plays every key at ROOT: no pitch to travel.
        let from = if self.at_root {
            self.slide.value()
        } else {
            exp2((f32::from(self.note.get()) - f32::from(note.get())) / 12.0) * self.slide.value()
        };
        self.slide = Glide::new(from, tau);
        self.slide.toward(1.0);
        // KEY POSITION: the finger heads for the new key's place, through
        // the aim's glide.
        if let Some(sc) = self.scrub_mut()
            && sc.key.is_some()
        {
            sc.key = Some(key_place(note));
        }
        self.note = note;
    }

    /// Note-off with no VCA route: `release_by(false)`.
    pub fn note_off(&mut self) {
        self.release_by(false);
    }

    /// TRON's tape fades through FADE's one-pole, the pressure pad lifting.
    /// WALK (short of HOLD in ONE) does only with no VCA route (`vca`
    /// false): with one, its ENV is the note's one release and FADE steps
    /// aside (private #698). ONE at HOLD ignores note-off (`sustains`); the other
    /// machines do nothing, their VCA lets go.
    pub fn release_by(&mut self, vca: bool) {
        if self.tron() || (self.model() == TapeModel::Walk && !self.hold && !vca) {
            // A tape run out already falls faster: key up never slows it.
            self.rel_k = self.rel_k.min(self.fade_k);
        }
    }

    /// A HOLD head plays (WALK ONE): the voice keeps its gate, so note-off
    /// changes nothing and the note ends at END.
    pub fn sustains(&self) -> bool {
        self.is_active() && self.hold
    }

    /// A fresh note is to come on an idle voice: its ramp starts from 0, not
    /// from the last note's sample (as `Ramp::hold`).
    pub fn hold(&mut self) {
        self.last = 0.0;
        self.age.hold();
    }

    /// A note sounds or waits on its source; one that ended this block
    /// (`Ending`) does not.
    pub fn is_active(&self) -> bool {
        self.state.is_active()
    }

    /// The model latched at the last note-on.
    pub fn model(&self) -> TapeModel {
        self.tape_machine().machine().model()
    }
}
