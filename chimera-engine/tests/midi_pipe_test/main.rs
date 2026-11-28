// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `DinPipe`: both parser layers into the note queue and the control ring.
//! What the retired `MidiParser` + `route` queued is frozen here as
//! `old_route_queued`.

use chimera_engine::midi_in::{
    self, CTRL_RING_LEN, CTRL_USB_LEN, CtrlEvent, CtrlPorts, CtrlRing, DinPipe, DinSinks, Left,
    PipeSlot, Port, Sinks, UsbSlot,
};
use chimera_engine::note_queue::{
    BendEvent, ChannelMode, ChannelModeEvent, Expr, ExprEvent, InEvent, NOTE_QUEUE_LEN,
    NoteConsumer, NoteEvent, NoteKind, NoteProducer, NoteQueue, RealTime, SustainEvent,
};
use chimera_engine::{MidiNote, Velocity};
use chimera_midi::ctl::{Ctl, DataValue, Dir, FreeCc, Sel};
use chimera_midi::value::{Channel, U7, U14};
use proptest::prelude::*;

mod cables;
mod ctrl;
mod expression;
mod pedals;
mod rings;
mod route;
mod slots;

mod sysex_in;

fn ch(c: u8) -> Channel {
    Channel::new(c).unwrap()
}

fn u7(v: u8) -> U7 {
    U7::new(v).unwrap()
}

#[derive(Default)]
struct Rec {
    notes: Vec<InEvent>,
    ctrl: Vec<CtrlEvent>,
    refuse: bool,
}

impl Sinks for Rec {
    fn note(&mut self, e: InEvent) -> bool {
        if self.refuse {
            return false;
        }
        self.notes.push(e);
        true
    }
    fn ctrl(&mut self, e: CtrlEvent) -> bool {
        if self.refuse {
            return false;
        }
        self.ctrl.push(e);
        true
    }
}

fn pipe(bytes: &[u8]) -> Rec {
    let mut p = DinPipe::new();
    let mut r = Rec::default();
    p.feed(bytes, &mut r);
    r
}

fn on(c: u8, n: u8, v: u8) -> InEvent {
    InEvent::Note(NoteEvent {
        channel: ch(c),
        note: MidiNote::new(n).unwrap(),
        kind: NoteKind::On(Velocity::new(v).unwrap()),
    })
}

fn off(c: u8, n: u8) -> InEvent {
    InEvent::Note(NoteEvent {
        channel: ch(c),
        note: MidiNote::new(n).unwrap(),
        kind: NoteKind::Off,
    })
}

fn mode(c: u8, mode: ChannelMode) -> InEvent {
    InEvent::Mode(ChannelModeEvent {
        channel: ch(c),
        mode,
    })
}

fn expr(c: u8, expr: Expr) -> InEvent {
    InEvent::Expr(ExprEvent {
        channel: ch(c),
        expr,
    })
}

/// A port's slot as its shell drives it: DIN's through `midi_in::feed`
/// and `idle` (the USART1 ISR's path), USB's through its own.
trait Slot {
    fn new() -> Self;
    /// Empty: DIN's receiver timed out; USB's poll retries what is owed.
    fn feed(&mut self, bytes: &[u8], out: &mut DinSinks<'_, '_>);
}

impl Slot for PipeSlot {
    fn new() -> Self {
        PipeSlot::new()
    }

    fn feed(&mut self, bytes: &[u8], out: &mut DinSinks<'_, '_>) {
        if bytes.is_empty() {
            midi_in::idle(self, out);
        } else {
            midi_in::feed(self, bytes, out);
        }
    }
}

impl Slot for UsbSlot {
    fn new() -> Self {
        UsbSlot::new()
    }

    fn feed(&mut self, bytes: &[u8], out: &mut DinSinks<'_, '_>) {
        UsbSlot::feed(self, bytes, out);
    }
}

/// A slot into a note queue and a control ring, armed read off DIN's slot
/// as the ISR reads it to set the receiver timeout's interrupt.
struct Rig<P> {
    notes: NoteProducer<'static>,
    audio: NoteConsumer<'static>,
    ring: &'static CtrlRing,
    slot: P,
}

type Din = Rig<PipeSlot>;
/// USB's: held keys and pedals, `lost`.
type Usb = Rig<UsbSlot>;

impl<P: Slot> Rig<P> {
    fn new() -> Self {
        let (notes, audio) = Box::leak(Box::new(NoteQueue::new())).split().unwrap();
        Self {
            notes,
            audio,
            ring: Box::leak(Box::new(CtrlRing::new())),
            slot: P::new(),
        }
    }

    /// `bytes` in (`Slot::feed`), then what reached the queue and the ring.
    fn run(&mut self, bytes: &[u8]) -> (Vec<InEvent>, Vec<CtrlEvent>) {
        self.feed(bytes);
        self.take()
    }

    /// An empty feed: the poll's retry of what `lost` owes.
    fn settle(&mut self) -> Vec<InEvent> {
        self.run(&[]).0
    }

    /// Bytes fed, nothing popped.
    fn feed(&mut self, bytes: &[u8]) {
        let mut out = DinSinks {
            notes: &mut self.notes,
            ctrl: self.ring,
            sysex: None,
        };
        self.slot.feed(bytes, &mut out);
    }

    fn take(&mut self) -> (Vec<InEvent>, Vec<CtrlEvent>) {
        let heard = core::iter::from_fn(|| self.audio.pop()).collect();
        (heard, self.ring.drain().collect())
    }

    /// The queue filled to its last slot, as a host's burst leaves it.
    fn fill(&mut self) {
        while self.notes.push(off(15, 0)) {}
    }

    fn pop(&mut self, n: usize) {
        for _ in 0..n {
            self.audio.pop().unwrap();
        }
    }
}

impl Usb {
    /// `UsbSlot::lost`, then what reached the queue and the ring.
    fn lost(&mut self) -> (Vec<InEvent>, Vec<CtrlEvent>) {
        let mut out = DinSinks {
            notes: &mut self.notes,
            ctrl: self.ring,
            sysex: None,
        };
        self.slot.lost(&mut out);
        self.take()
    }
}

fn all_notes_off() -> Vec<InEvent> {
    (0..16).map(|c| mode(c, ChannelMode::NotesOff)).collect()
}

/// USB leaving Configured as the poll sees it: a reset always lets go; a
/// suspend only while USB holds a key or a pedal.
fn detach(usb: &mut Usb, left: Left) -> bool {
    let go = midi_in::lets_go(left, usb.slot.holds());
    if go {
        usb.lost();
    }
    go
}

fn pedal_up(c: u8) -> InEvent {
    InEvent::Sustain(SustainEvent {
        channel: ch(c),
        down: false,
    })
}
