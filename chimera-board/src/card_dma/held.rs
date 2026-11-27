// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ptr::{self, addr_of};
use core::sync::atomic::{Ordering, compiler_fence};

use chimera_fat::h7_spi::{
    self, ABORT, BURST_END, BurstLen, Cr1, GIVE, Op, POLLED, RegFault, TAKE, burst,
};
use chimera_fat::sd::NCR_BYTES;
use chimera_fat::sd_addr::CmdArg;
use chimera_fat::sd_proto::{
    CMD12, CmdIndex, ProtoError, STOP_BYTES, check_r1, command, stop_response,
};
use chimera_hal::card_bus::{Took, Wake};
use chimera_hal::units::BlockCount;
use cortex_m::asm::dmb;
use stm32h7xx_hal::pac;

use super::{
    BLOCKS_AT, BLOCKS_LEN, Dest, FF, Flying, Held, Line, READY_BYTES, RX, STATS, Staging, TX, Why,
    clear_streams, dma2, pend, staged, wait,
};
use crate::controls::now_ms;
use crate::sd::BUS;

/// TAKE's suspend and SPE off, without its save: a kept bus's CFG1 is
/// already this handler's, and SPE goes off before TSIZE is written.
const REARM: [Op; 3] = [Op::Suspend, Op::ClearFlags, Op::Cr1(Cr1::OFF)];

impl Held {
    /// The card IRQ's take; `None` if the bus is wanted (the give pends)
    /// or the HAL's transaction would not suspend (the bus given back).
    pub(super) fn take(line: &Line) -> Option<Held> {
        if BUS.take_or_want(now_ms()) == Took::Wanted {
            return None;
        }
        let mut h = Held { cfg1: 0 };
        match h.run(&TAKE, line, 0) {
            Ok(()) => Some(h),
            Err(_) => {
                give(h, line);
                None
            }
        }
    }

    /// Holds on for the next transfer, the watchdog's stamp renewed. No
    /// other taker runs between the give and the take: the UI is thread
    /// mode, the audio never takes and this handler doesn't nest. `None`
    /// if the take failed all the same: the bus isn't this handler's, so
    /// no op touches SPI2 again, and a fault is counted.
    pub(super) fn keep(self) -> Option<Held> {
        let _ = BUS.give();
        match BUS.take_or_want(now_ms()) {
            Took::Taken => Some(self),
            // Not the UI's turn either: `next` looked, and thread mode
            // can't ask one while this handler runs.
            Took::Wanted => {
                STATS.faults.fetch_add(1, Ordering::Relaxed);
                None
            }
        }
    }

    pub(super) fn spi(&self) -> &'static pac::spi1::RegisterBlock {
        // SAFETY: a `Held` exists only while `BUS.owner() == Owner::Stream`,
        // taken by this handler (`take`), so no other code touches SPI2's
        // registers; the UI takes the bus before any SPI2 access.
        unsafe { &*pac::SPI2::ptr() }
    }

    fn gpioe(&self) -> &'static pac::gpioa::RegisterBlock {
        // SAFETY: PE12 is the card's CS, driven by the UI's `SdSpi` only
        // while it holds the bus; a `Held` means this handler does (as
        // `spi`). BSRR's writes are atomic, and touch only PE12.
        unsafe { &*pac::GPIOE::ptr() }
    }

    /// CS low.
    pub(super) fn select(&self) {
        self.gpioe().bsrr.write(|w| w.br12().set_bit());
    }

    /// CS high.
    pub(super) fn deselect(&self) {
        self.gpioe().bsrr.write(|w| w.bs12().set_bit());
    }

    /// One `Op`, one register access (or one bounded wait).
    fn op(&mut self, op: Op, line: &Line, dest: u32) -> Result<(), RegFault> {
        let spi = self.spi();
        let d = dma2();
        let bounded = |ok: bool| {
            if ok {
                Ok(())
            } else {
                Err(RegFault::Timeout(op))
            }
        };
        match op {
            Op::Suspend => {
                if spi.cr1.read().cstart().is_started() {
                    spi.cr1.modify(|_, w| w.csusp().requested());
                    return bounded(wait(line.reg_wait, || spi.sr.read().susp().is_suspended()));
                }
            }
            Op::WaitEot => {
                return bounded(wait(line.reg_wait, || spi.sr.read().eot().is_completed()));
            }
            Op::CheckErrors => {
                let sr = spi.sr.read();
                if sr.ovr().is_overrun() {
                    return Err(RegFault::Ovr);
                }
                if sr.modf().is_fault() {
                    return Err(RegFault::Modf);
                }
            }
            Op::ClearFlags => spi.ifcr.write(|w| {
                w.eotc()
                    .clear()
                    .txtfc()
                    .clear()
                    .suspc()
                    .clear()
                    .ovrc()
                    .clear();
                w.modfc().clear().udrc().clear().tifrec().clear()
            }),
            // SAFETY: `Cr1` holds only ON and OFF, both with SSI (I3).
            Op::Cr1(c) => spi.cr1.write(|w| unsafe { w.bits(c.bits()) }),
            Op::Start => spi.cr1.modify(|_, w| w.cstart().started()),
            Op::AfcntrOn => spi.cfg2.modify(|_, w| w.afcntr().controlled()),
            Op::MasterOn => spi.cfg2.modify(|_, w| w.master().master()),
            Op::SaveCfg1 => self.cfg1 = spi.cfg1.read().bits(),
            Op::SetMbr => spi.cfg1.modify(|_, w| w.mbr().bits(line.mbr.bits())),
            // SAFETY: the value `SaveCfg1` read from this register: TAKE's
            // first op, before any that can fail (`h7_spi::TAKE`).
            Op::RestoreCfg1 => spi.cfg1.write(|w| unsafe { w.bits(self.cfg1) }),
            Op::Tsize(n) => {
                let n = n.map_or(0, BurstLen::as_u16);
                spi.cr2.modify(|_, w| w.tsize().bits(n));
            }
            Op::RxDma(on) => spi.cfg1.modify(|_, w| w.rxdmaen().bit(on)),
            Op::TxDma(on) => spi.cfg1.modify(|_, w| w.txdmaen().bit(on)),
            Op::ClearStreams => clear_streams(d),
            Op::StreamsOn(n) => {
                // Every view of the staging is gone (it borrows the `Held`
                // this burst spends) and the CPU's writes to it are done.
                dmb();
                compiler_fence(Ordering::Release);
                let n = n.as_u16();
                let (rx, tx) = (&d.st[RX], &d.st[TX]);
                // A stream still on ignores NDTR and M0AR: it would run
                // this burst on the last one's address.
                if rx.cr.read().en().is_enabled() || tx.cr.read().en().is_enabled() {
                    return Err(RegFault::StreamOn);
                }
                rx.ndtr.write(|w| w.ndt().bits(n));
                // SAFETY: `dest` is inside `DMA_BUF` with `n` bytes after it
                // (`Dest::of`), in D2 SRAM, which DMA2 reaches; or, armed by
                // a bench's `inject te` alone, DTCM, which it can't: a
                // transfer error that writes nothing (`bench::aim`).
                rx.m0ar.write(|w| unsafe { w.m0a().bits(dest) });
                rx.cr.modify(|_, w| w.en().enabled());
                tx.ndtr.write(|w| w.ndt().bits(n));
                // SAFETY: `FF`, a byte in AXI flash; TX's memory side
                // doesn't increment.
                tx.m0ar
                    .write(|w| unsafe { w.m0a().bits(addr_of!(FF) as u32) });
                tx.cr.modify(|_, w| w.en().enabled());
            }
            Op::StreamsOff => {
                let (rx, tx) = (&d.st[RX], &d.st[TX]);
                rx.cr.modify(|_, w| w.en().disabled());
                tx.cr.modify(|_, w| w.en().disabled());
                return bounded(wait(line.reg_wait, || {
                    rx.cr.read().en().is_disabled() && tx.cr.read().en().is_disabled()
                }));
            }
        }
        Ok(())
    }

    fn run(&mut self, ops: &[Op], line: &Line, dest: u32) -> Result<(), RegFault> {
        h7_spi::run(ops, |o| self.op(o, line, dest))
    }

    /// SPE off, then the endless polled transaction.
    pub(super) fn polled(&mut self, line: &Line) -> Result<(), Why> {
        self.run(&REARM, line, 0)
            .and_then(|()| self.run(&POLLED, line, 0))
            .map_err(Why::Reg)
    }

    /// One byte each way, each side bounded.
    fn xfer(&self, b: u8, line: &Line) -> Result<u8, Why> {
        let spi = self.spi();
        if !wait(line.reg_wait, || spi.sr.read().txp().is_not_full()) {
            return Err(Why::Bound);
        }
        // SAFETY: TXDR, written a byte at a time as the HAL does (8-bit
        // frames), through its cell.
        unsafe { ptr::write_volatile(UnsafeCell::raw_get(addr_of!(spi.txdr).cast()), b) };
        if !wait(line.reg_wait, || spi.sr.read().rxp().is_not_empty()) {
            return Err(Why::Bound);
        }
        // SAFETY: RXDR, read a byte at a time as the HAL does.
        Ok(unsafe { ptr::read_volatile(addr_of!(spi.rxdr).cast::<u8>()) })
    }

    /// A command, then R1 within NCR.
    pub(super) fn command(&self, idx: CmdIndex, arg: CmdArg, line: &Line) -> Result<(), Why> {
        for b in command(idx, arg) {
            self.xfer(b, line)?;
        }
        for _ in 0..NCR_BYTES {
            let r1 = self.xfer(0xFF, line)?;
            if r1 & 0x80 == 0 {
                return check_r1(r1).map_err(Why::Proto);
            }
        }
        Err(Why::Proto(ProtoError::Timeout))
    }

    /// DO reads 0xFF within `READY_BYTES`: a card still busy is left to
    /// a later pick, never waited out here.
    pub(super) fn ready(&self, line: &Line) -> Result<(), Why> {
        for _ in 0..READY_BYTES {
            if self.xfer(0xFF, line)? == 0xFF {
                return Ok(());
            }
        }
        Err(Why::Busy)
    }

    /// CMD12 and its answer; the busy after it drains by DMA. The inner
    /// `Err` is a stop error: the blocks before it stand (I8).
    pub(super) fn stop(&mut self, line: &Line) -> Result<Result<(), ProtoError>, Why> {
        self.polled(line)?;
        for b in command(CMD12, CmdArg::ZERO) {
            self.xfer(b, line)?;
        }
        let mut r = [0xFF; STOP_BYTES];
        for b in &mut r {
            *b = self.xfer(0xFF, line)?;
        }
        Ok(stop_response(&r))
    }

    /// CS high, then one 0xFF so the card lets DO go.
    pub(super) fn end(&mut self, line: &Line) {
        self.deselect();
        if self.polled(line).is_ok() {
            let _ = self.xfer(0xFF, line);
        }
    }

    /// The staging, read while both streams are off.
    pub(super) fn staging(&mut self) -> Staging<'_> {
        // The DMA's writes are done before its TC; the flag was read from
        // the device, then come these normal loads.
        dmb();
        compiler_fence(Ordering::Acquire);
        Staging(PhantomData)
    }

    /// A burst into `dest`.
    pub(super) fn fly(mut self, dest: Dest, line: &Line) -> Result<Flying, (Flying, Why)> {
        match self.run(&burst(dest.n), line, dest.at) {
            Ok(()) => Ok(Flying(self)),
            Err(e) => Err((Flying(self), Why::Reg(e))),
        }
    }
}

impl Flying {
    /// The burst's end: the streams are off.
    pub(super) fn land(self, line: &Line) -> Result<Held, (Flying, Why)> {
        let Flying(mut h) = self;
        match h.run(&BURST_END, line, 0) {
            Ok(()) => Ok(h),
            Err(e) => Err((Flying(h), Why::Reg(e))),
        }
    }

    /// Both streams stopped, SPE off, every flag cleared, whatever the
    /// burst had done.
    pub(super) fn ground(self, line: &Line) -> Held {
        let Flying(mut h) = self;
        let _ = h7_spi::run_all(&ABORT, |o| h.op(o, line, 0));
        h
    }
}

/// GIVE, then the bus; a give that finds it wanted pends. Every op runs
/// past a failed suspend, so CFG1 (MBR, the DMA enables) is always the
/// HAL's again.
pub(super) fn give(mut h: Held, line: &Line) {
    let _ = h7_spi::run_all(&GIVE, |o| h.op(o, line, 0));
    if BUS.give() == Wake::Pend {
        pend();
    }
}

impl Staging<'_> {
    /// The read's bytes up to `upto`, a burst just landed at their end:
    /// the data its bursts packed before it, then the burst.
    pub(super) fn landed(&mut self, upto: usize) -> Option<&mut [u8]> {
        (upto <= BLOCKS_LEN).then(|| {
            // SAFETY: inside `blocks` (checked above); the streams are off
            // and this borrows the `Held` mutably, so nothing else touches
            // the buffer; this job's bursts (a fill's earlier pieces too)
            // wrote every byte up to `upto` (`advance`'s one use).
            unsafe { core::slice::from_raw_parts_mut(staged(BLOCKS_AT), upto) }
        })
    }

    /// The data of a fill's `blocks`, packed whole by its landings.
    pub(super) fn chunk(&self, blocks: BlockCount) -> Option<&[u8]> {
        let n = usize::try_from(blocks.bytes().get()).ok()?;
        (n <= BLOCKS_LEN).then(|| {
            // SAFETY: inside `blocks`; every block of the read landed its
            // 512 B there, so all `n` bytes are written; streams off.
            unsafe { core::slice::from_raw_parts(staged(BLOCKS_AT), n) }
        })
    }
}
