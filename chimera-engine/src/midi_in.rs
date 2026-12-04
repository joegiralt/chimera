// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! MIDI in, split at the source (MIDI map spec § 1): notes, bend, the
//! pedal, channel mode and real-time go to the note queue; every other
//! controller to the control ring, which the UI drains. A turning knob never
//! fills the note queue, and only the UI edits the Sound.
//!
//! `DinPipe` runs both parser layers in bank 2, behind `MidiDoor`: a shell
//! hands its bytes to `feed` (one door call per ISR entry, spec § 7.2).
//! USB's shell feeds its own slot the same way, and `lost` on detach.
//! Closed, MIDI in is deaf, notes included (spec § 13): no bank-1 parser.

use core::sync::atomic::{AtomicU32, Ordering};

use chimera_midi::ctl::Controllers;
use chimera_midi::sense::Sensing;
use chimera_midi::stream::{FaultCounts, Parser};
use chimera_midi::value::Channel;

use crate::MidiChannel;
use crate::midi_map::codec::{self, Bounds, MapRecord};
use crate::midi_map::{KeptMap, MidiMap};
use crate::note_queue::{
    ChannelMode, ChannelModeEvent, InEvent, NoteEvent, NoteKind, SustainEvent,
};
use crate::storage::{RecordBuf, RecordTag, RecordWriter};
use chimera_hal::store::StoreError;

mod channels;
mod ctrl;
mod pipe;
mod program;
mod slots;

use channels::AutoLatch;
pub use channels::{PART_CHANNELS, PartChannels, ROUTES, Routes};
pub use ctrl::{CTRL_RING_LEN, CTRL_USB_LEN, CtrlEvent, CtrlPorts, CtrlRing};
pub use program::{HOLD_BLOCKS, HOLD_LEN, NoteHold, PROGRAM_IN, PROGRAM_PENDING, hold, lets_go};
pub use slots::{DinSinks, PipeSlot, UsbSlot};

/// A controller number, 0..=127.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cc(u8);

/// Bank select (0, 32), RPN/NRPN (6, 38, 96–101), sustain (64) and
/// channel mode (120–127): never mapped (spec § 4).
const RESERVED: [u8; 19] = [
    0, 6, 32, 38, 64, 96, 97, 98, 99, 100, 101, 120, 121, 122, 123, 124, 125, 126, 127,
];

/// `RESERVED` as bits, so a test is one shift.
const RESERVED_MASK: u128 = {
    let (mut m, mut i) = (0, 0);
    while i < RESERVED.len() {
        m |= 1u128 << RESERVED[i];
        i += 1;
    }
    m
};

impl Cc {
    pub const fn new(n: u8) -> Option<Self> {
        if n <= 127 { Some(Self(n)) } else { None }
    }

    pub const fn get(self) -> u8 {
        self.0
    }

    pub fn is_reserved(self) -> bool {
        RESERVED_MASK >> self.0 & 1 != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CcEvent {
    pub channel: MidiChannel,
    pub cc: Cc,
    /// 0..=127.
    pub value: u8,
}

/// What `UiState::hear_ccs` takes: a control event off the ring, or a
/// test's plain CC, which may name a number no binding can take (learn
/// says so).
pub trait HeardCc: Copy {
    fn heard(self) -> HeardEv;
}

/// The port a control message came in on, and an identity reply goes
/// out of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Port {
    Din,
    Usb,
}

impl Port {
    pub const ALL: [Port; 2] = [Port::Din, Port::Usb];
    pub const COUNT: usize = Port::ALL.len();
}

/// One message for the UI, either way it came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeardEv {
    Ctrl(Port, CtrlEvent),
    Cc(CcEvent),
}

impl HeardCc for CcEvent {
    fn heard(self) -> HeardEv {
        HeardEv::Cc(self)
    }
}

/// DIN's, untagged.
impl HeardCc for CtrlEvent {
    fn heard(self) -> HeardEv {
        HeardEv::Ctrl(Port::Din, self)
    }
}

impl HeardCc for (Port, CtrlEvent) {
    fn heard(self) -> HeardEv {
        HeardEv::Ctrl(self.0, self.1)
    }
}

/// Where a pipe's events go; `false`: refused (full), the event is lost.
pub trait Sinks {
    fn note(&mut self, e: InEvent) -> bool;
    fn ctrl(&mut self, e: CtrlEvent) -> bool;
    /// A manufacturer's SysEx body for the UI's SysEx bindings (private #846);
    /// a sink that keeps none takes it and drops it.
    fn sysex(&mut self, _body: &[u8]) -> bool {
        true
    }
}

/// The longest SysEx body the UI hears: a parameter message, not a dump.
pub const SX_LEN: usize = chimera_midi::sxmap::MAX_LEN;
/// Bodies a port holds for the UI: a lap's worth of an editor's knob.
pub const SX_SLOTS: usize = 4;
const _: () = assert!(
    SX_SLOTS.is_power_of_two(),
    "`SxRing` indexes by `% SX_SLOTS`"
);

/// One port's SysEx bodies for the UI, as `CtrlRing`: one producer, one
/// consumer, a slot's length then its bytes, published by `tail`. Full,
/// the newest is dropped.
pub struct SxRing {
    slots: [[AtomicU32; 1 + SX_LEN / 4]; SX_SLOTS],
    head: AtomicU32,
    tail: AtomicU32,
}

impl Default for SxRing {
    fn default() -> Self {
        Self::new()
    }
}

impl SxRing {
    pub const fn new() -> Self {
        Self {
            slots: [const { [const { AtomicU32::new(0) }; 1 + SX_LEN / 4] }; SX_SLOTS],
            head: AtomicU32::new(0),
            tail: AtomicU32::new(0),
        }
    }

    /// Producer side only: `false` if full or longer than `SX_LEN`.
    pub fn push(&self, body: &[u8]) -> bool {
        let tail = self.tail.load(Ordering::Relaxed);
        if body.len() > SX_LEN
            || tail.wrapping_sub(self.head.load(Ordering::Acquire)) as usize >= SX_SLOTS
        {
            return false;
        }
        let slot = &self.slots[tail as usize % SX_SLOTS];
        slot[0].store(body.len() as u32, Ordering::Relaxed);
        for (w, c) in slot[1..].iter().zip(body.chunks(4)) {
            let mut b = [0; 4];
            b[..c.len()].copy_from_slice(c);
            w.store(u32::from_le_bytes(b), Ordering::Relaxed);
        }
        self.tail.store(tail.wrapping_add(1), Ordering::Release);
        true
    }

    /// Consumer side only: the oldest body into `out`, its length.
    pub fn pop(&self, out: &mut [u8; SX_LEN]) -> Option<usize> {
        let head = self.head.load(Ordering::Relaxed);
        if head == self.tail.load(Ordering::Acquire) {
            return None;
        }
        let slot = &self.slots[head as usize % SX_SLOTS];
        let n = (slot[0].load(Ordering::Relaxed) as usize).min(SX_LEN);
        for (c, w) in out.chunks_mut(4).zip(&slot[1..]) {
            c.copy_from_slice(&w.load(Ordering::Relaxed).to_le_bytes());
        }
        self.head.store(head.wrapping_add(1), Ordering::Release);
        Some(n)
    }
}

/// Each port's SysEx bodies, by `Port`: global, as `played`'s; the UI
/// drains a port's on its `CtrlEvent::SysEx`.
pub static SYSEX_IN: [SxRing; Port::COUNT] = [SxRing::new(), SxRing::new()];

/// What a pipe lost or ignored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PipeStats {
    pub faults: FaultCounts,
    /// Events the note queue refused.
    pub refused: u16,
    /// Events the control ring refused, apart: a ring nobody drains fills
    /// without a note lost.
    pub ctrl_refused: u16,
}

impl PipeStats {
    /// Every fault layer 1 counted.
    pub fn fault_total(&self) -> u32 {
        let f = self.faults;
        [
            f.orphan,
            f.interrupted,
            f.sysex_cut,
            f.sysex_overflow,
            f.undefined,
        ]
        .iter()
        .map(|&n| u32::from(n))
        .sum()
    }
}

/// One source's byte stream, both parser layers: the note path to the note
/// queue, every other controller to the control ring.
/// A SysEx body's room: an MTS bulk dump with its bank, 407 B (private #217),
/// with `tuning`; without it (the bench builds, for their AXI) the 32 B a
/// controller's messages need.
pub const SYSEX_LEN: usize = if cfg!(feature = "tuning") { 408 } else { 32 };

pub struct DinPipe {
    parser: Parser<SYSEX_LEN>,
    ctl: Controllers,
    sense: Sensing,
    stats: PipeStats,
    /// A bit a channel whose NotesOff `lost` owes the queue.
    owed: u16,
    pedals: Pedals,
    expr: ExprOwed,
    auto: AutoLatch,
}

/// Each channel's wheel, pressure and timbre the queue refused, latest
/// wins: owed until it takes them, so the last value always lands (a
/// dropped final 0 would hold a source up). Poly pressure, per key, is not
/// kept.
struct ExprOwed {
    /// Bit `3 × channel + kind`: kind 0 the wheel, 1 the pressure, 2 the
    /// timbre (ADR 0252).
    bits: u64,
    v: [[u8; 3]; 16],
}

/// The pedals a source holds on the note queue, and the pedal-ups `lost`
/// owes it.
struct Pedals {
    /// A bit a channel whose pedal the queue took down: cleared by its
    /// pedal-up or Reset All Controllers.
    down: u16,
    /// A bit a channel whose pedal-up the queue has yet to take, after
    /// every owed NotesOff.
    up: u16,
}

/// The keys USB's host holds on the note queue. USB's alone (`UsbSlot`):
/// only its poll reads them, so DIN's pipe carries none.
struct Held {
    /// A bit a key, a word a channel: set by a note-on the queue took,
    /// cleared by its note-off, NotesOff or SoundOff. A count a channel
    /// would be fooled by a stray note-off (256 B against 16).
    keys: [u128; 16],
}

/// How USB left Configured (`chimera_midi::usb::Edge`).
pub use chimera_midi::usb::Left;

/// `DinPipe::feed` as the door carries it.
pub type MidiFeed = fn(&mut PipeSlot, &[u8], &mut DinSinks<'_, '_>);
/// `DinPipe::idle` as the door carries it.
pub type MidiIdle = fn(&mut PipeSlot, &mut DinSinks<'_, '_>);

/// `midi_map::codec::decode` as the door carries it.
pub type MapDecode = fn(MapRecord, &[u8], Option<&mut MidiMap>) -> Result<u16, Bounds>;
/// `midi_map::codec::encode` as the door carries it.
pub type MapEncode = fn(&MidiMap, &mut RecordBuf);

/// MIDI in's entries in bank 2's door: the pipe's two layers, the map's
/// codec, and MPE's zone reads for the audio (ADR 0252).
#[repr(C)]
pub struct MidiDoor {
    pub feed: MidiFeed,
    pub idle: MidiIdle,
    pub decode_map: MapDecode,
    pub encode_map: MapEncode,
    pub mpe: fn(crate::mpe::Call<'_>),
}

impl MidiDoor {
    pub const DOOR: MidiDoor = MidiDoor {
        feed: DinPipe::door_feed,
        idle: DinPipe::door_idle,
        decode_map: codec::decode,
        encode_map: codec::encode,
        mpe: crate::mpe::kern::call,
    };
}

/// The door's entries: `feed` and `idle` on a shell's slot and sinks,
/// `DinPipe`'s so `bank2.x`'s glob places them.
impl DinPipe {
    fn door_feed(slot: &mut PipeSlot, bytes: &[u8], out: &mut DinSinks<'_, '_>) {
        slot.built().feed(bytes, &mut out.erased());
    }

    fn door_idle(slot: &mut PipeSlot, out: &mut DinSinks<'_, '_>) {
        slot.built().idle(&mut out.erased());
    }

    /// `door_feed` on USB's ring, for a caller already in bank 2 (USB's
    /// poll): no door call. Not generic, so it builds at this crate's
    /// level as the door's: built at the board's, the machine outliner put
    /// a call into bank 2 in a bank-1 outline.
    #[inline(never)]
    pub fn usb_feed(slot: &mut UsbSlot, bytes: &[u8], out: &mut DinSinks<'_, '_, CTRL_USB_LEN>) {
        slot.feed(bytes, &mut out.erased());
    }

    /// `UsbSlot::lost`, as `usb_feed`.
    #[inline(never)]
    pub fn usb_lost(slot: &mut UsbSlot, out: &mut DinSinks<'_, '_, CTRL_USB_LEN>) {
        slot.lost(&mut out.erased());
    }

    /// `UsbSlot::feed_msg`, as `usb_feed`.
    #[inline(never)]
    pub fn usb_feed_msg(slot: &mut UsbSlot, msg: &[u8], out: &mut DinSinks<'_, '_, CTRL_USB_LEN>) {
        slot.feed_msg(msg, &mut out.erased());
    }

    /// `usb_feed_msg` on DIN's ring size, as `usb_feed_short`.
    #[inline(never)]
    pub fn usb_feed_msg_short(slot: &mut UsbSlot, msg: &[u8], out: &mut DinSinks<'_, '_>) {
        slot.feed_msg(msg, &mut out.erased());
    }

    /// `usb_feed` on DIN's ring size: builds without the map.
    #[inline(never)]
    pub fn usb_feed_short(slot: &mut UsbSlot, bytes: &[u8], out: &mut DinSinks<'_, '_>) {
        slot.feed(bytes, &mut out.erased());
    }

    /// `usb_lost` on DIN's ring size, as `usb_feed_short`.
    #[inline(never)]
    pub fn usb_lost_short(slot: &mut UsbSlot, out: &mut DinSinks<'_, '_>) {
        slot.lost(&mut out.erased());
    }
}

/// `bytes` through `slot`'s pipe into `out`, through bank 2's door with
/// `bank2`: closed, they are dropped, notes too (spec § 13).
#[inline(always)]
pub fn feed(slot: &mut PipeSlot, bytes: &[u8], out: &mut DinSinks<'_, '_>) {
    #[cfg(feature = "bank2")]
    crate::bank2::DOOR_CELL.with(|d| (d.midi.feed)(slot, bytes, out));
    #[cfg(not(feature = "bank2"))]
    DinPipe::door_feed(slot, bytes, out);
}

/// The receiver timed out (`DinPipe::idle`), as `feed`: closed, nothing.
#[inline(always)]
pub fn idle(slot: &mut PipeSlot, out: &mut DinSinks<'_, '_>) {
    #[cfg(feature = "bank2")]
    crate::bank2::DOOR_CELL.with(|d| (d.midi.idle)(slot, out));
    #[cfg(not(feature = "bank2"))]
    DinPipe::door_idle(slot, out);
}

/// A map record checked and, with `m`, decoded (`codec::decode`) through
/// bank 2's door with `bank2`: closed, it is not read, `m` keeps its
/// empty map and nothing is skipped (spec § 6.4); over a full record is
/// `Bounds`, as open, so the Part's `KeptMap` holds any it passes (private #815).
#[inline(always)]
pub fn decode_map(r: MapRecord, p: &[u8], m: Option<&mut MidiMap>) -> Result<u16, Bounds> {
    #[cfg(feature = "bank2")]
    return crate::bank2::DOOR_CELL
        .with(|d| (d.midi.decode_map)(r, p, m))
        .unwrap_or(if p.len() > crate::midi_map::KEPT_LEN {
            Err(Bounds)
        } else {
            Ok(0)
        });
    #[cfg(not(feature = "bank2"))]
    codec::decode(r, p, m)
}

/// Record `tag`'s payload `p` onto `k` if it is a map record bank 2's
/// closed door leaves unread (private #815).
#[inline(never)]
pub fn keep_map(k: &mut KeptMap, tag: RecordTag, p: &[u8]) {
    let r = match tag {
        RecordTag::MidiMap => MapRecord::Legacy,
        RecordTag::Bindings => MapRecord::Bindings,
        _ => return,
    };
    #[cfg(feature = "bank2")]
    if !crate::bank2::DOOR_CELL.is_open() {
        // Over a full record: `decode_map` refuses the file.
        let _ = k.keep(r, p);
    }
    #[cfg(not(feature = "bank2"))]
    let _ = (k, r, p);
}

/// `k`'s record, under its tag, into `w`.
pub fn put_kept(k: &KeptMap, w: &mut RecordWriter<'_>) -> Result<(), StoreError> {
    match k.get() {
        Some((MapRecord::Legacy, p)) => w.put(RecordTag::MidiMap, p),
        Some((MapRecord::Bindings, p)) => w.put(RecordTag::Bindings, p),
        None => Ok(()),
    }
}

/// `m` as a `Bindings` payload into `out` (`codec::encode`), as
/// `decode_map`: closed, nothing.
#[inline(always)]
pub fn encode_map(m: &MidiMap, out: &mut RecordBuf) {
    #[cfg(feature = "bank2")]
    crate::bank2::DOOR_CELL.with(|d| (d.midi.encode_map)(m, out));
    #[cfg(not(feature = "bank2"))]
    codec::encode(m, out);
}

/// Whether `decode_map` and `encode_map` reach the codec: bank 2's door
/// is open, or this build has no bank 2.
#[inline(always)]
pub fn map_codec_open() -> bool {
    #[cfg(feature = "bank2")]
    return crate::bank2::DOOR_CELL.is_open();
    #[cfg(not(feature = "bank2"))]
    true
}

/// A sink that counts refusals, each sink's apart, settles what `lost`
/// owes, and keeps USB's `Held`.
struct Counted<'a, S: Sinks + ?Sized> {
    out: &'a mut S,
    stats: &'a mut PipeStats,
    owed: &'a mut u16,
    pedals: &'a mut Pedals,
    expr: &'a mut ExprOwed,
    held: Option<&'a mut Held>,
}

impl<S: Sinks + ?Sized> Counted<'_, S> {
    fn note(&mut self, e: InEvent) {
        self.push(e);
    }

    /// Refused while NotesOff are owed, so none overtakes them; `false`:
    /// refused. A refused wheel or pressure is owed, not counted
    /// (`ExprOwed`). What lets go (a note-off, a pedal up, a channel mode)
    /// never waits on owed expression: a paced drain (ADR 0366) can hold a
    /// queue past `EXPR_RESERVE` for blocks, and a note-off refused there
    /// is lost, its note stuck.
    fn push(&mut self, e: InEvent) -> bool {
        let lets_go = matches!(
            e,
            InEvent::Note(NoteEvent {
                kind: NoteKind::Off,
                ..
            }) | InEvent::Sustain(SustainEvent { down: false, .. })
                | InEvent::Mode(_)
        );
        let ok = self.settle(!lets_go) && self.out.note(e);
        self.expr.heard(e, ok);
        if ok {
            self.pedals.heard(e);
            if let Some(h) = self.held.as_deref_mut() {
                h.heard(e);
            }
            true
        } else {
            if !matches!(e, InEvent::Expr(_)) {
                self.stats.refused = self.stats.refused.saturating_add(1);
            }
            false
        }
    }

    /// The owed NotesOff, then the owed pedal-ups (the voices a NotesOff
    /// leaves sustained go with the pedal), lowest channel first, then the
    /// owed expression if `expression`, until one is refused; `true`: none
    /// left.
    fn settle(&mut self, expression: bool) -> bool {
        for (bits, up) in [(&mut *self.owed, false), (&mut self.pedals.up, true)] {
            while *bits != 0 {
                let channel = Channel::clamped(bits.trailing_zeros() as u8);
                let e = if up {
                    InEvent::Sustain(SustainEvent {
                        channel,
                        down: false,
                    })
                } else {
                    InEvent::Mode(ChannelModeEvent {
                        channel,
                        mode: ChannelMode::NotesOff,
                    })
                };
                if !self.out.note(e) {
                    return false;
                }
                *bits &= *bits - 1;
            }
        }
        while let Some(e) = self.expr.next().filter(|_| expression) {
            if !self.out.note(e) {
                return false;
            }
            self.expr.heard(e, true);
        }
        true
    }

    fn ctrl(&mut self, e: CtrlEvent) -> bool {
        let took = self.out.ctrl(e);
        if !took {
            self.stats.ctrl_refused = self.stats.ctrl_refused.saturating_add(1);
        }
        took
    }

    fn sysex(&mut self, body: &[u8]) {
        if !self.out.sysex(body) {
            self.stats.ctrl_refused = self.stats.ctrl_refused.saturating_add(1);
        }
    }

    fn mode(&mut self, channel: Channel, mode: ChannelMode) -> bool {
        self.push(InEvent::Mode(ChannelModeEvent { channel, mode }))
    }
}
