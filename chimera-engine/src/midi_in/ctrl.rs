// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::sync::atomic::{AtomicU32, Ordering};

use chimera_midi::ctl::{Ctl, DataValue, Dir, FreeCc, Sel};
use chimera_midi::value::{Channel, U7, U14};

use crate::MidiNote;

use super::Port;

/// What the UI hears from a source beyond the note path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CtrlEvent {
    Ctl(Channel, Ctl),
    /// A Device Inquiry; `dev` is the device byte it named (7F or ours).
    Identity {
        dev: U7,
    },
    /// Active Sensing armed, then silent past the timeout.
    SensingLost,
    /// A SysEx body waits in the port's `SYSEX_IN` (private #846).
    SysEx,
    /// A note-on on MIDI CONFIG › CONTROL's SEQUENCER channel: ORBIT's KEY
    /// (ADR 0254).
    Key(MidiNote),
    /// Reset All Controllers on this channel: expression back to 127 (ADR
    /// 0263). Its own event, so learn never hears it as a CC.
    Reset(Channel),
}

const T_CC: u32 = 0;
const T_COARSE: u32 = 1;
const T_FINE: u32 = 2;
const T_STEP: u32 = 3;
const T_PROGRAM: u32 = 4;
const T_PRESSURE: u32 = 5;
const T_IDENTITY: u32 = 6;
const T_LOST: u32 = 7;
const T_SYSEX: u32 = 8;
const T_KEY: u32 = 9;
const T_RESET: u32 = 10;
// Every tag its own (ADR 0254: KEY's 8 met SYSEX's on the merge).
const _: () = {
    let t = [
        T_CC, T_COARSE, T_FINE, T_STEP, T_PROGRAM, T_PRESSURE, T_IDENTITY, T_LOST, T_SYSEX, T_KEY,
        T_RESET,
    ];
    let mut i = 0;
    while i < t.len() {
        let mut j = i + 1;
        while j < t.len() {
            assert!(t[i] != t[j], "two CtrlEvent tags alike");
            j += 1;
        }
        i += 1;
    }
};

fn sel_bits(s: Sel) -> u32 {
    match s {
        Sel::Rpn(v) => u32::from(v.get()) << 1,
        Sel::Nrpn(v) => u32::from(v.get()) << 1 | 1,
    }
}

fn sel_of(bits: u32) -> Option<Sel> {
    let v = U14::new((bits >> 1 & 0x3FFF) as u16)?;
    Some(if bits & 1 != 0 {
        Sel::Nrpn(v)
    } else {
        Sel::Rpn(v)
    })
}

impl CtrlEvent {
    /// Two words: `[tag << 4 | channel, payload]`.
    pub fn pack(self) -> [u32; 2] {
        let (tag, ch, pay) = match self {
            CtrlEvent::Ctl(c, ctl) => {
                let (tag, pay) = match ctl {
                    Ctl::Cc { cc, value } => {
                        (T_CC, u32::from(cc.get()) | u32::from(value.get()) << 8)
                    }
                    Ctl::Data {
                        sel,
                        value: DataValue::Coarse(v),
                    } => (T_COARSE, sel_bits(sel) | u32::from(v.get()) << 16),
                    Ctl::Data {
                        sel,
                        value: DataValue::Fine(v),
                    } => (T_FINE, sel_bits(sel) | u32::from(v.get()) << 16),
                    Ctl::Step { sel, dir } => {
                        (T_STEP, sel_bits(sel) | u32::from(dir == Dir::Down) << 16)
                    }
                    Ctl::Program { bank, program } => (
                        T_PROGRAM,
                        u32::from(program.get())
                            | bank.map_or(0, |b| 1 << 7 | u32::from(b.get()) << 8),
                    ),
                    Ctl::Pressure(v) => (T_PRESSURE, u32::from(v.get())),
                };
                (tag, c.get(), pay)
            }
            CtrlEvent::Identity { dev } => (T_IDENTITY, 0, u32::from(dev.get())),
            CtrlEvent::SensingLost => (T_LOST, 0, 0),
            CtrlEvent::SysEx => (T_SYSEX, 0, 0),
            CtrlEvent::Key(k) => (T_KEY, 0, u32::from(k.get())),
            CtrlEvent::Reset(c) => (T_RESET, c.get(), 0),
        };
        [tag << 4 | u32::from(ch), pay]
    }

    pub fn unpack([head, p]: [u32; 2]) -> Option<Self> {
        let c = Channel::new((head & 15) as u8);
        let u7 = |v: u32| U7::new((v & 0xFF) as u8);
        let ctl = |ctl| Some(CtrlEvent::Ctl(c?, ctl));
        match head >> 4 {
            T_CC => ctl(Ctl::Cc {
                cc: FreeCc::new((p & 0xFF) as u8)?,
                value: u7(p >> 8)?,
            }),
            T_COARSE => ctl(Ctl::Data {
                sel: sel_of(p)?,
                value: DataValue::Coarse(u7(p >> 16)?),
            }),
            T_FINE => ctl(Ctl::Data {
                sel: sel_of(p)?,
                value: DataValue::Fine(U14::new((p >> 16) as u16)?),
            }),
            T_STEP => ctl(Ctl::Step {
                sel: sel_of(p)?,
                dir: if p >> 16 & 1 != 0 { Dir::Down } else { Dir::Up },
            }),
            T_PROGRAM => ctl(Ctl::Program {
                bank: if p & 0x80 != 0 {
                    Some(U14::new((p >> 8) as u16)?)
                } else {
                    None
                },
                program: u7(p & 0x7F)?,
            }),
            T_PRESSURE => ctl(Ctl::Pressure(u7(p)?)),
            T_IDENTITY => Some(CtrlEvent::Identity { dev: u7(p)? }),
            T_LOST => Some(CtrlEvent::SensingLost),
            T_SYSEX => Some(CtrlEvent::SysEx),
            T_KEY => Some(CtrlEvent::Key(MidiNote::new((p & 0x7F) as u8)?)),
            T_RESET => Some(CtrlEvent::Reset(c?)),
            _ => None,
        }
    }
}

/// DIN's ring: 3 bytes a millisecond fill few slots a UI lap.
pub const CTRL_RING_LEN: usize = 64;
/// USB's: a host's burst lands whole in a few milliseconds; 3,780 B (420
/// note pairs, each with a CC) dropped 160 CCs from 64 slots on the unit.
pub const CTRL_USB_LEN: usize = 512;

/// One producer (an ISR or a MIDI thread), one consumer (the UI); head and
/// tail free-running, the slot `counter % N` (a power of two), the same
/// `Acquire`/`Release` pairing as `note_queue`'s. Two words a slot, written
/// whole before `tail` publishes them, so a full ring drops whole events and a reader never sees
/// half of one (an NRPN's address and value travel together).
pub struct CtrlRing<const N: usize = CTRL_RING_LEN> {
    slots: [[AtomicU32; 2]; N],
    /// Next event to pop (the consumer's only).
    head: AtomicU32,
    /// Next slot to push (the producer's only).
    tail: AtomicU32,
    dropped: AtomicU32,
}

impl<const N: usize> Default for CtrlRing<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> CtrlRing<N> {
    pub const fn new() -> Self {
        const { assert!(N.is_power_of_two()) };
        Self {
            slots: [const { [AtomicU32::new(0), AtomicU32::new(0)] }; N],
            head: AtomicU32::new(0),
            tail: AtomicU32::new(0),
            dropped: AtomicU32::new(0),
        }
    }

    /// Producer side only. `false`: full, the whole event dropped. `head`
    /// `Acquire` pairs with `pop`'s `Release`; the `Release` on `tail`
    /// publishes the slot.
    #[inline]
    pub fn push(&self, e: CtrlEvent) -> bool {
        self.tx().push(e)
    }

    /// The producer's side, its size a value.
    #[inline(always)]
    pub(super) fn tx(&self) -> RingTx<'_> {
        RingTx {
            slots: &self.slots,
            head: &self.head,
            tail: &self.tail,
            dropped: &self.dropped,
        }
    }

    /// Consumer side only. `tail` `Acquire` pairs with `push`'s `Release`;
    /// the `Release` on `head` frees the slot.
    pub fn pop(&self) -> Option<CtrlEvent> {
        let head = self.head.load(Ordering::Relaxed);
        if head == self.tail.load(Ordering::Acquire) {
            return None;
        }
        let slot = &self.slots[head as usize % N];
        let bits = [
            slot[0].load(Ordering::Relaxed),
            slot[1].load(Ordering::Relaxed),
        ];
        self.head.store(head.wrapping_add(1), Ordering::Release);
        CtrlEvent::unpack(bits)
    }

    /// Consumer side: every event waiting, oldest first.
    pub fn drain(&self) -> impl Iterator<Item = CtrlEvent> + '_ {
        core::iter::from_fn(|| self.pop())
    }

    /// Consumer side: every event waiting dropped unread, as a build with
    /// no MIDI map drains it (`tail` `Acquire` as `pop`'s).
    #[inline]
    pub fn clear(&self) {
        self.head
            .store(self.tail.load(Ordering::Acquire), Ordering::Release);
    }

    /// Events dropped because the ring was full.
    pub fn dropped(&self) -> u32 {
        self.dropped.load(Ordering::Relaxed)
    }
}

/// A ring's producer side with its size a value, not a type: DIN's ring
/// and USB's push through one parser (`PipeSinks`, ADR 0251). `slots`'
/// length is the ring's `N`, a power of two.
pub(super) struct RingTx<'a> {
    slots: &'a [[AtomicU32; 2]],
    head: &'a AtomicU32,
    tail: &'a AtomicU32,
    dropped: &'a AtomicU32,
}

impl RingTx<'_> {
    /// `CtrlRing::push`.
    #[inline(always)]
    pub(super) fn push(&self, e: CtrlEvent) -> bool {
        let n = self.slots.len();
        let tail = self.tail.load(Ordering::Relaxed);
        if tail.wrapping_sub(self.head.load(Ordering::Acquire)) as usize >= n {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        let slot = &self.slots[tail as usize & (n - 1)];
        let [a, b] = e.pack();
        slot[0].store(a, Ordering::Relaxed);
        slot[1].store(b, Ordering::Relaxed);
        self.tail.store(tail.wrapping_add(1), Ordering::Release);
        true
    }
}

/// MIDI in's control rings, one a `Port`: DIN's at DIN's rate, USB's at
/// `U` slots, a host's burst. Each port's poll pushes its own; the UI is
/// the one consumer.
pub struct CtrlPorts<const U: usize = CTRL_USB_LEN> {
    pub din: CtrlRing,
    pub usb: CtrlRing<U>,
}

impl<const U: usize> Default for CtrlPorts<U> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const U: usize> CtrlPorts<U> {
    pub const fn new() -> Self {
        Self {
            din: CtrlRing::new(),
            usb: CtrlRing::new(),
        }
    }

    /// Consumer side: every event waiting, DIN's then USB's, each tagged
    /// with its port. A `from_fn`, not a `Chain`, whose overrides a `dyn`
    /// caller would link.
    #[inline(always)]
    pub fn drain(&self) -> impl Iterator<Item = (Port, CtrlEvent)> + '_ {
        let mut din = true;
        core::iter::from_fn(move || {
            if din {
                match self.din.pop() {
                    Some(e) => return Some((Port::Din, e)),
                    None => din = false,
                }
            }
            self.usb.pop().map(|e| (Port::Usb, e))
        })
    }

    /// Consumer side: both dropped unread.
    #[inline(always)]
    pub fn clear(&self) {
        self.din.clear();
        self.usb.clear();
    }
}
