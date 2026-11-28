// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::mem::MaybeUninit;

use chimera_midi::stream::Parser;

use crate::note_queue::{InEvent, NoteProducer};

use super::ctrl::{CTRL_RING_LEN, CtrlEvent, CtrlRing, RingTx};
use super::{DinPipe, Held, PipeStats, Sinks, SxRing};

/// A shell's sinks: its note queue's producer and its control ring. The
/// door's pipe pushes to them directly, so the pushes run in bank 2 with it
/// (no vtable, nothing of them left in bank 1's stub).
pub struct DinSinks<'a, 'q, const N: usize = CTRL_RING_LEN> {
    pub notes: &'a mut NoteProducer<'q>,
    pub ctrl: &'a CtrlRing<N>,
    /// The port's `SYSEX_IN` ring, where a UI drains it (`midi-map`);
    /// `None`, a manufacturer's SysEx is dropped (private #846).
    pub sysex: Option<&'a SxRing>,
}

impl<const N: usize> Sinks for DinSinks<'_, '_, N> {
    #[inline]
    fn note(&mut self, e: InEvent) -> bool {
        self.notes.push(e)
    }

    #[inline]
    fn ctrl(&mut self, e: CtrlEvent) -> bool {
        self.ctrl.push(e)
    }

    /// The marker first: refused, no body waits that no marker drains.
    #[inline]
    fn sysex(&mut self, body: &[u8]) -> bool {
        let Some(sx) = self.sysex else {
            return true;
        };
        self.ctrl.push(CtrlEvent::SysEx) && sx.push(body)
    }
}

impl<'q, const N: usize> DinSinks<'_, 'q, N> {
    /// The same sinks, the ring's size a value.
    #[inline(always)]
    pub(super) fn erased(&mut self) -> PipeSinks<'_, 'q> {
        PipeSinks {
            notes: &mut *self.notes,
            ctrl: self.ctrl.tx(),
            sysex: self.sysex,
        }
    }
}

/// `DinSinks` of either ring: the one type the door's and USB's entries
/// run the pipe on, so its parser links once, not once a ring size (ADR
/// 0251).
pub(super) struct PipeSinks<'a, 'q> {
    notes: &'a mut NoteProducer<'q>,
    ctrl: RingTx<'a>,
    sysex: Option<&'a SxRing>,
}

impl Sinks for PipeSinks<'_, '_> {
    #[inline]
    fn note(&mut self, e: InEvent) -> bool {
        self.notes.push(e)
    }

    #[inline]
    fn ctrl(&mut self, e: CtrlEvent) -> bool {
        self.ctrl.push(e)
    }

    /// `DinSinks::sysex`: the marker first, then the body.
    #[inline]
    fn sysex(&mut self, body: &[u8]) -> bool {
        let Some(sx) = self.sysex else {
            return true;
        };
        self.ctrl.push(CtrlEvent::SysEx) && sx.push(body)
    }
}

/// A shell's pipe, built by the door on its first bytes: a `static` of it is
/// all zero (`.bss`), so bank 1 carries no image of `DinPipe::new` (~290 B)
/// and never runs its stores.
pub struct PipeSlot {
    ready: bool,
    pipe: MaybeUninit<DinPipe>,
}

impl Default for PipeSlot {
    fn default() -> Self {
        Self::new()
    }
}

impl PipeSlot {
    pub const fn new() -> Self {
        Self {
            ready: false,
            pipe: MaybeUninit::uninit(),
        }
    }

    /// The pipe, once bytes have reached it.
    #[inline(always)]
    pub fn pipe(&self) -> Option<&DinPipe> {
        // SAFETY: `ready` is set only by `built`, after it writes `pipe`.
        self.ready.then(|| unsafe { self.pipe.assume_init_ref() })
    }

    /// As of the last `feed`; nothing counted before the first.
    #[inline(always)]
    pub fn stats(&self) -> PipeStats {
        self.pipe().map_or_else(PipeStats::default, DinPipe::stats)
    }

    /// NotesOff or pedal-ups `lost` still owes the queue, or a refused
    /// wheel, pressure or timbre (`ExprOwed`): an empty `feed` retries them. Field
    /// reads, so bank 1's shells may poll it (private #884).
    #[inline(always)]
    pub fn owes(&self) -> bool {
        self.pipe()
            .is_some_and(|p| p.owed != 0 || p.pedals.up != 0 || p.expr.bits != 0)
    }

    /// Active Sensing armed as of the last `feed` or `idle`; nothing
    /// before the first. A field read, as `stats`.
    #[inline(always)]
    pub fn sensing_armed(&self) -> bool {
        self.pipe().is_some_and(DinPipe::sensing_armed)
    }

    /// The pipe, built first if it is not yet. Inlined into the door's
    /// entries, so `DinPipe::new` runs in bank 2.
    #[inline(always)]
    pub(super) fn built(&mut self) -> &mut DinPipe {
        if !self.ready {
            self.pipe.write(DinPipe::new());
            self.ready = true;
        }
        // SAFETY: written above or by an earlier call, which set `ready`.
        unsafe { self.pipe.assume_init_mut() }
    }
}

/// USB's pipe, and the keys and pedals its host holds (`Held`): `lost`
/// lets go of them. Zero is empty, as `PipeSlot`.
pub struct UsbSlot {
    slot: PipeSlot,
    held: Held,
}

impl Default for UsbSlot {
    fn default() -> Self {
        Self::new()
    }
}

impl UsbSlot {
    pub const fn new() -> Self {
        Self {
            slot: PipeSlot::new(),
            held: Held { keys: [0; 16] },
        }
    }

    /// A key or pedal the queue took down that nothing has let go since.
    #[inline(always)]
    pub fn holds(&self) -> bool {
        self.slot.pipe().is_some_and(|p| p.pedals.down != 0)
            || self.held.keys.iter().any(|&k| k != 0)
    }

    /// What its pipe owes (`PipeSlot::owes`).
    #[inline(always)]
    pub fn owes(&self) -> bool {
        self.slot.owes()
    }

    /// As of the last `feed`; nothing counted before the first.
    #[inline(always)]
    pub fn stats(&self) -> PipeStats {
        self.slot.stats()
    }

    /// `DinPipe::feed`, keeping what the host holds. Inlined into
    /// `DinPipe`'s entries, so it runs in bank 2 with them.
    #[inline(always)]
    pub fn feed<S: Sinks + ?Sized>(&mut self, bytes: &[u8], out: &mut S) {
        self.slot.built().run(bytes, out, Some(&mut self.held));
    }

    /// One whole channel message (a Part cable's, ADR 0243) through the
    /// pipe's controllers and sinks past its parser, so cable 0's SysEx
    /// or running status around it stands.
    #[inline(always)]
    pub fn feed_msg<S: Sinks + ?Sized>(&mut self, msg: &[u8], out: &mut S) {
        let p = self.slot.built();
        let kept = core::mem::replace(&mut p.parser, Parser::new());
        p.run(msg, out, Some(&mut self.held));
        p.parser = kept;
        p.stats.faults = p.parser.faults();
    }

    /// The host went away (`DinPipe::lost`): every key and pedal let go.
    #[inline(always)]
    pub fn lost<S: Sinks + ?Sized>(&mut self, out: &mut S) {
        self.slot.built().lost(out, Some(&mut self.held));
    }
}
