// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::sync::atomic::Ordering;

use chimera_midi::ctl::{Controllers, Ctl, Heard};
use chimera_midi::sense::Sensing;
use chimera_midi::stream::{self, Event, FaultCounts, Parsed, Parser, RealTime as Rt, Voice};
use chimera_midi::sysex;
use chimera_midi::value::{Channel, U7};

use crate::MidiChannel;
use crate::note_queue::{
    ChannelMode, ChannelModeEvent, Expr, ExprEvent, InEvent, NoteKind, RealTime,
};

use super::channels::{AutoLatch, ROUTES};
use super::ctrl::CtrlEvent;
use super::program::{PROGRAM_IN, PROGRAM_PENDING};
use super::{Counted, DinPipe, ExprOwed, Held, Pedals, PipeStats, SX_LEN, Sinks};

impl ExprOwed {
    const NONE: Self = Self {
        bits: 0,
        v: [[0; 3]; 16],
    };

    /// `e` taken (`ok`) or refused: a refused wheel, pressure or timbre is
    /// owed, a taken one clears what was. Owed values go ahead of anything
    /// later (`settle`), so a reset after one still has the last word.
    /// A Reset All Controllers taken drops what its channel owes: an owed
    /// value after it would undo the reset (ADR 0366's note-offs, which a
    /// reset is among, never wait on owed expression).
    pub(super) fn heard(&mut self, e: InEvent, ok: bool) {
        if let InEvent::Mode(ChannelModeEvent {
            channel,
            mode: ChannelMode::ResetControllers,
        }) = e
            && ok
        {
            self.bits &= !(0b111 << (3 * (usize::from(channel.get()) & 15)));
            return;
        }
        let InEvent::Expr(ExprEvent { channel, expr }) = e else {
            return;
        };
        let (k, v) = match expr {
            Expr::Wheel(v) => (0, v),
            Expr::Pressure(v) => (1, v),
            Expr::Timbre(v) => (2, v),
            Expr::Poly(..) => return,
        };
        let c = usize::from(channel.get()) & 15;
        let bit = 1 << (3 * c + k);
        if ok {
            self.bits &= !bit;
        } else {
            (self.bits, self.v[c][k]) = (self.bits | bit, v.get());
        }
    }

    /// The lowest owed event.
    pub(super) fn next(&self) -> Option<InEvent> {
        let i = self.bits.trailing_zeros() as usize;
        let v = U7::new(*self.v.get(i / 3)?.get(i % 3)?)?;
        let expr = match i % 3 {
            0 => Expr::Wheel(v),
            1 => Expr::Pressure(v),
            _ => Expr::Timbre(v),
        };
        Some(InEvent::Expr(ExprEvent {
            channel: Channel::clamped((i / 3) as u8),
            expr,
        }))
    }
}

impl Pedals {
    pub(super) fn heard(&mut self, e: InEvent) {
        match e {
            InEvent::Sustain(p) => {
                let bit = 1 << (p.channel.get() & 15);
                if p.down {
                    self.down |= bit;
                } else {
                    self.down &= !bit;
                }
            }
            InEvent::Mode(m) if m.mode == ChannelMode::ResetControllers => {
                self.down &= !(1 << (m.channel.get() & 15));
            }
            _ => {}
        }
    }
}

impl Held {
    /// A channel's word; masked, so no bounds check's panic data lands in
    /// bank 1's anonymous constants.
    fn keys(&mut self, c: MidiChannel) -> &mut u128 {
        &mut self.keys[usize::from(c.get()) & 15]
    }

    pub(super) fn heard(&mut self, e: InEvent) {
        match e {
            InEvent::Note(n) => {
                let k = self.keys(n.channel);
                let bit = 1u128 << n.note.get();
                match n.kind {
                    NoteKind::On(_) => *k |= bit,
                    NoteKind::Off => *k &= !bit,
                }
            }
            // Pedals only (`Pedals::heard`), or a program change's mark
            // (ADR 0366): the keys stay down.
            InEvent::Mode(m)
                if matches!(m.mode, ChannelMode::ResetControllers | ChannelMode::Program) => {}
            InEvent::Mode(m) => *self.keys(m.channel) = 0,
            _ => {}
        }
    }
}

impl Default for DinPipe {
    fn default() -> Self {
        Self::new()
    }
}

impl DinPipe {
    pub const fn new() -> Self {
        Self {
            parser: Parser::new(),
            ctl: Controllers::new(),
            sense: Sensing::Off,
            stats: PipeStats {
                faults: FaultCounts {
                    orphan: 0,
                    interrupted: 0,
                    sysex_cut: 0,
                    sysex_overflow: 0,
                    undefined: 0,
                },
                refused: 0,
                ctrl_refused: 0,
            },
            owed: 0,
            pedals: Pedals { down: 0, up: 0 },
            expr: ExprOwed::NONE,
            auto: AutoLatch::NONE,
        }
    }

    /// Empty, it queues what `lost` still owes: the poll's retry.
    pub fn feed<S: Sinks + ?Sized>(&mut self, bytes: &[u8], out: &mut S) {
        self.run(bytes, out, None);
    }

    /// `feed`, keeping `held` (USB's) by what the queue takes. One copy:
    /// the door's and USB's entries share it.
    #[inline(never)]
    pub(super) fn run<S: Sinks + ?Sized>(
        &mut self,
        bytes: &[u8],
        out: &mut S,
        mut held: Option<&mut Held>,
    ) {
        Counted {
            out: &mut *out,
            stats: &mut self.stats,
            owed: &mut self.owed,
            pedals: &mut self.pedals,
            expr: &mut self.expr,
            held: held.as_deref_mut(),
        }
        .settle(true);
        for &b in bytes {
            let Some(parsed) = self.parser.push(b) else {
                continue;
            };
            let mut sink = Counted {
                out: &mut *out,
                stats: &mut self.stats,
                owed: &mut self.owed,
                pedals: &mut self.pedals,
                expr: &mut self.expr,
                held: held.as_deref_mut(),
            };
            match parsed {
                Parsed::RealTime(rt) => match rt {
                    Rt::Clock => sink.note(InEvent::Rt(RealTime::Clock)),
                    Rt::Start => sink.note(InEvent::Rt(RealTime::Start)),
                    Rt::Continue => sink.note(InEvent::Rt(RealTime::Continue)),
                    Rt::Stop => sink.note(InEvent::Rt(RealTime::Stop)),
                    Rt::ActiveSensing => self.sense.heard(rt),
                    Rt::Reset => {
                        self.ctl = Controllers::new();
                        self.auto = AutoLatch::NONE;
                        // What a busy queue refuses is owed, as `lost`'s: a
                        // NotesOff for a refused SoundOff, a pedal-up for a
                        // refused ResetControllers (no note sticks). The
                        // other controllers it would reset (bend, mod) are
                        // not owed: they stay where they were.
                        for c in 0..16 {
                            let (channel, bit) = (Channel::clamped(c), 1 << c);
                            if !sink.mode(channel, ChannelMode::SoundOff) {
                                *sink.owed |= bit;
                            }
                            if !sink.mode(channel, ChannelMode::ResetControllers) {
                                sink.pedals.up |= sink.pedals.down & bit;
                                sink.pedals.down &= !bit;
                            }
                        }
                    }
                },
                Parsed::Event(Event::Voice(c, v)) => {
                    // MIDI CONFIG › CONTROL (ADR 0254): SEQUENCER's notes
                    // are ORBIT's KEY, never played; AUTO's play the focus.
                    if ROUTES.seq() == Some(c)
                        && matches!(v, Voice::NoteOn { .. } | Voice::NoteOff { .. })
                    {
                        if let Voice::NoteOn { key, .. } = v {
                            sink.ctrl(CtrlEvent::Key(key));
                        }
                        continue;
                    }
                    let mut to = self.auto.voice(c, v);
                    while to != 0 {
                        let c = Channel::clamped(to.trailing_zeros() as u8);
                        to &= to - 1;
                        // The wheel and pressure feed their matrix sources; the
                        // wheel and channel pressure reach the map too.
                        if let Some(e) = InEvent::expr(c, &v) {
                            sink.note(e);
                        }
                        match InEvent::from_event(c, &v) {
                            Some(e) => sink.note(e),
                            None => match self.ctl.hear(c, v) {
                                Heard::Ctl(ctl) => {
                                    // Queued, a program change holds its
                                    // channel's notes till the UI applies it
                                    // (private #515).
                                    if sink.ctrl(CtrlEvent::Ctl(c, ctl))
                                        && matches!(ctl, Ctl::Program { .. })
                                        && PROGRAM_IN.load(Ordering::Relaxed)
                                    {
                                        PROGRAM_PENDING
                                            .fetch_or(1 << (c.get() & 15), Ordering::Release);
                                        // Its place among the notes: the
                                        // hold holds only what follows it
                                        // (ADR 0366). Pending first, so the
                                        // hold never meets the mark unset.
                                        sink.mode(c, ChannelMode::Program);
                                    }
                                }
                                Heard::Note | Heard::Consumed => {}
                            },
                        }
                    }
                }
                Parsed::Event(Event::Mode(c, m)) => {
                    let mut to = self.auto.mode(c, m);
                    while to != 0 {
                        let c = Channel::clamped(to.trailing_zeros() as u8);
                        to &= to - 1;
                        if let Some(e) = InEvent::from_mode(c, m) {
                            sink.note(e);
                        }
                        // GM resets expression with the rest (ADR 0263).
                        if matches!(m, stream::ChannelMode::ResetAllControllers) {
                            sink.ctrl(CtrlEvent::Reset(c));
                        }
                    }
                }
                Parsed::Event(Event::SysEx(s)) => {
                    // MTS retunes the MTS table at once (ADR 0240).
                    if let Some(m) = sysex::mts(s, U7::ZERO) {
                        m.each(|k, o| crate::tuning::set_mts(k.get(), o));
                    }
                    if sysex::request(s, U7::ZERO).is_some()
                        && let Some(dev) = s.bytes().get(1).and_then(|&d| U7::new(d))
                    {
                        sink.ctrl(CtrlEvent::Identity { dev });
                    } else if !matches!(s.bytes().first(), Some(0x7E | 0x7F) | None)
                        && s.bytes().len() <= SX_LEN
                    {
                        // A manufacturer's message: a SysEx binding's, maybe;
                        // a longer one (a dump) is none's.
                        sink.sysex(s.bytes());
                    }
                }
                Parsed::Event(Event::Common(_) | Event::Fault(_)) => {}
            }
        }
        self.stats.faults = self.parser.faults();
    }

    /// The receiver timeout fired: if Active Sensing was armed, every Part
    /// lets go and the UI hears it.
    pub fn idle<S: Sinks + ?Sized>(&mut self, out: &mut S) {
        if self.sense.timed_out() {
            self.lost(out, None);
        }
    }

    /// The source went away (DIN's sensing timed out, USB's bus reset or
    /// suspend): every Part lets go and the UI hears it (USB's only when it
    /// held a key or pedal: a re-enumeration says nothing); then every pedal
    /// the source has down is lifted. NotesOff and pedal-ups a full
    /// queue refuses are owed, each channel's once, and go ahead of
    /// anything fed after (`feed`); a refusal counts in `refused` (private #865),
    /// as no byte may follow to count it.
    #[inline(never)]
    pub(super) fn lost<S: Sinks + ?Sized>(&mut self, out: &mut S, mut held: Option<&mut Held>) {
        let told = self.pedals.down != 0
            || held
                .as_deref()
                .is_none_or(|h| h.keys.iter().any(|&k| k != 0));
        self.owed = u16::MAX;
        self.auto = AutoLatch::NONE;
        self.pedals.up |= self.pedals.down;
        self.pedals.down = 0;
        if let Some(h) = held.as_deref_mut() {
            h.keys = [0; 16];
        }
        let mut sink = Counted {
            out,
            stats: &mut self.stats,
            owed: &mut self.owed,
            pedals: &mut self.pedals,
            expr: &mut self.expr,
            held,
        };
        if !sink.settle(true) {
            sink.stats.refused = sink.stats.refused.saturating_add(1);
        }
        if told {
            sink.ctrl(CtrlEvent::SensingLost);
        }
    }

    /// A field read, so bank 1's ISR may call it: armed, it sets the
    /// receiver timeout's interrupt.
    #[inline(always)]
    pub fn sensing_armed(&self) -> bool {
        self.sense.armed()
    }

    /// As of the last `feed`. A field read, so bank 1 may call it closed.
    #[inline(always)]
    pub fn stats(&self) -> PipeStats {
        self.stats
    }
}
