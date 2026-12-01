// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::bank2::DOOR_CELL;
use chimera_image::regs::{
    CR_LOCK, CR_START, ERASE_TIMEOUT_MS, KEYS, SR_DBECCERR, SR_SNECCERR, WORD_TIMEOUT_MS, busy,
    erase_cr, ms_cycles, program_cr, relock_cr, settle,
};
use chimera_image::slot::{SlotRead, Word};
use chimera_image::{
    BANK2_BASE, BANK2_LEN, Bank2Memory, Bank2Sector, Bank2Word, Flash, FlashFail, ImageRead,
    ReadFail, Slot,
};
use cortex_m::peripheral::DWT;

use crate::ui_thread::UiThread;

use super::{FlashBank2, Marked, Mpu2, bank2, clear_flags, cr, mpu, set_mpu, sr};

/// Bank 2 read live: volatile loads through region 2, uncached in `Read`
/// and `Write`, and in `Open` cached only since the last whole-cache
/// invalidate (nothing writes bank 2 while it is open); a double ECC error
/// in SR2 after them is an `Err`. Bounded to bank 2, and only while region
/// 2 maps it.
pub struct FlashRead;

impl ImageRead for FlashRead {
    fn read(&mut self, off: u32, buf: &mut [u8]) -> Result<(), ReadFail> {
        let len = u32::try_from(buf.len()).map_err(|_| ReadFail)?;
        let end = off.checked_add(len).ok_or(ReadFail)?;
        if end > BANK2_LEN || !mpu().readable() {
            return Err(ReadFail);
        }
        if len == 0 {
            return Ok(());
        }
        let at = BANK2_BASE + off;
        for (a, b) in (at..).zip(buf.iter_mut()) {
            // SAFETY: `a` is inside bank 2 (`end <= BANK2_LEN`), which
            // region 2 maps readable (`mpu()`); a load never programs or
            // erases flash.
            *b = unsafe { core::ptr::read_volatile(a as *const u8) };
        }
        if bank2().sr.read().bits() & SR_DBECCERR != 0 {
            return Err(ReadFail);
        }
        Ok(())
    }
}

// SAFETY: `read` loads this chip's bank 2 at `BANK2_BASE + off`, live
// (volatile; region 2 uncached, or cached only since bank 2 last changed). A double ECC error either
// faults (no data returned) or sets SR2.DBECCERR, which is `Err`.
unsafe impl Bank2Memory for FlashRead {}

/// CR2 unlocked; dropping it relocks, whatever happened.
pub(super) struct Unlocked(());

impl Unlocked {
    /// Bank 2 idle, then KEYR2's key sequence if CR2 is locked.
    pub(super) fn new() -> Result<Self, FlashFail> {
        if busy(sr()) {
            return Err(FlashFail::Busy);
        }
        if cr() & CR_LOCK != 0 {
            for key in KEYS {
                // SAFETY: KEYR2 takes the two documented keys in order; it
                // unlocks bank 2's CR only, never the option bytes.
                bank2().keyr.write(|w| unsafe { w.bits(key) });
            }
        }
        let u = Unlocked(());
        if cr() & CR_LOCK != 0 {
            return Err(FlashFail::Locked);
        }
        Ok(u)
    }

    /// `v` from `erase_cr` or `program_cr`, or either with START.
    pub(super) fn set_cr(&self, v: u32) {
        // SAFETY: a CR2 word from `erase_cr` (one of S0–S7) or `program_cr`,
        // maybe with START: neither can hold a bank erase.
        bank2().cr.write(|w| unsafe { w.bits(v) });
        cortex_m::asm::dsb();
    }
}

impl Drop for Unlocked {
    fn drop(&mut self) {
        // SAFETY: sets LOCK, which only a new key sequence clears, and when
        // idle clears PG, SER and START (`relock_cr`).
        bank2()
            .cr
            .write(|w| unsafe { w.bits(relock_cr(cr(), sr())) });
    }
}

/// Polls SR2 until idle, an error flag, or `limit` cycles from `start`.
pub(super) fn wait(start: u32, limit: u32) -> Result<(), FlashFail> {
    loop {
        let s = sr();
        let late = DWT::cycle_count().wrapping_sub(start) > limit;
        match settle(s, late) {
            Some(f) => return Err(f),
            None if !busy(s) => return Ok(()),
            None => {}
        }
    }
}

impl FlashBank2 {
    #[cfg_attr(
        feature = "sd-probe",
        expect(unused_variables, reason = "the SD probe has no watchdog")
    )]
    pub fn new(cpu_hz: u32, thread: UiThread) -> Self {
        DOOR_CELL.close();
        set_mpu(Mpu2::Write);
        FlashBank2 {
            cpu_hz,
            #[cfg(not(feature = "sd-probe"))]
            thread,
            clock: crate::clocks::counting(),
        }
    }

    /// `writable`, and a moving cycle counter: without one an op stuck
    /// busy would hang the boot, before the watchdog is armed.
    pub(super) fn ready(&self) -> Result<(), FlashFail> {
        Self::writable()?;
        if self.clock {
            Ok(())
        } else {
            Err(FlashFail::NoClock)
        }
    }

    /// Still as `new` left it: region 2 `Write`, the door closed. Anything
    /// else (the caller reopened it) refuses the op as `NotWritable`:
    /// nothing erases code a door may run, or stores through a region not
    /// mapped for it.
    fn writable() -> Result<(), FlashFail> {
        if mpu() == Mpu2::Write && !DOOR_CELL.is_open() {
            Ok(())
        } else {
            Err(FlashFail::NotWritable)
        }
    }

    /// The word at `w` as the flash holds it now.
    fn held(w: Bank2Word) -> [u32; 8] {
        let mut got = [0; 8];
        for (a, x) in (w.get()..).step_by(4).zip(got.iter_mut()) {
            // SAFETY: an aligned word inside bank 2 (`Bank2Word`), region 2
            // `Write` (`writable`); a load never programs or erases.
            *x = unsafe { core::ptr::read_volatile(a as *const u32) };
        }
        got
    }
}

impl ImageRead for FlashBank2 {
    /// `Err` unless still `writable`.
    fn read(&mut self, off: u32, buf: &mut [u8]) -> Result<(), ReadFail> {
        Self::writable().map_err(|_| ReadFail)?;
        clear_flags();
        FlashRead.read(off, buf)
    }
}

// SAFETY: `read` is `FlashRead`'s, and only with region 2 `Write`
// (`writable`): strongly-ordered, uncached, live; SR2 cleared first, so
// its DBECCERR is this read's.
unsafe impl Bank2Memory for FlashBank2 {}

// SAFETY: the registers are bank 2's own (`bank2()`); an erase names a
// `Bank2Sector` (S0–S7) through `erase_cr`, a program a `Bank2Word`
// (inside bank 2) under `program_cr`; neither can start a bank erase. Each runs
// only with region 2 `Write` and the door closed, and returns `Ok` only
// once SR2 shows the op done with no error flag.
unsafe impl Flash for FlashBank2 {
    /// Clear SR2, SER with `s`'s SNB at ×32, START, then BSY and QW polled
    /// against `ERASE_TIMEOUT_MS`. No retry.
    fn erase(&mut self, s: Bank2Sector) -> Result<(), FlashFail> {
        // An install erases up to eight, each up to `ERASE_TIMEOUT_MS`.
        #[cfg(not(feature = "sd-probe"))]
        crate::watchdog::ui_alive_now(self.thread);
        let start = DWT::cycle_count();
        self.ready()?;
        let u = Unlocked::new()?;
        clear_flags();
        let v = erase_cr(cr(), s);
        u.set_cr(v);
        u.set_cr(v | CR_START);
        wait(start, ms_cycles(ERASE_TIMEOUT_MS, self.cpu_hz))
    }

    /// Refused unless erased; clear SR2, PG at ×32, the eight words, DSB,
    /// then WBNE and QW polled against `WORD_TIMEOUT_MS`.
    fn program(&mut self, w: Bank2Word, data: &[u8; 32]) -> Result<(), FlashFail> {
        self.ready()?;
        if Self::held(w) != [u32::MAX; 8] {
            return Err(FlashFail::NotErased);
        }
        let u = Unlocked::new()?;
        clear_flags();
        u.set_cr(program_cr(cr()));
        let (words, _) = data.as_chunks::<4>();
        for (a, &b) in (w.get()..).step_by(4).zip(words) {
            let x = u32::from_le_bytes(b);
            // SAFETY: an aligned word of a flash word in bank 2
            // (`Bank2Word`), region 2 `Write`, CR2.PG set: the store fills
            // bank 2's write buffer, eight make one 256-bit word.
            unsafe { core::ptr::write_volatile(a as *mut u32, x) };
        }
        cortex_m::asm::dsb();
        wait(DWT::cycle_count(), ms_cycles(WORD_TIMEOUT_MS, self.cpu_hz))
    }
}

/// SCB_CCR.BFHFNMIGN: at FAULTMASK's priority, a precise data bus fault is
/// ignored and its load returns.
const CCR_BFHFNMIGN: u32 = 1 << 8;

/// SR2's ECC flags, read and then cleared: (double, single corrected).
fn clear_ecc() -> (bool, bool) {
    let s = sr();
    // SAFETY: CCR2's two ECC clear bits only.
    bank2()
        .ccr
        .write(|w| unsafe { w.bits(SR_DBECCERR | SR_SNECCERR) });
    (s & SR_DBECCERR != 0, s & SR_SNECCERR != 0)
}

/// The guard's reads (spec § 3.2): one 32-byte word, masked. Region 2 must
/// be `Write` (strongly-ordered, uncached: the load reaches the flash, so
/// its flags are its own). FAULTMASK, then CCR.BFHFNMIGN, the eight loads,
/// BFHFNMIGN cleared, `cpsie f`; only then SR2's ECC flags are read and
/// cleared, so a fault the mask did not swallow (pended, not precise) still
/// finds DBECCERR in the HardFault handler, which resets on the caller's
/// slot mark. The mask spans this one word, never the scan.
impl SlotRead for FlashBank2 {
    fn word(&mut self, addr: u32) -> Word {
        let w = Bank2Word::new(addr).expect("a guard read inside bank 2");
        assert_eq!(mpu(), Mpu2::Write);
        clear_flags();
        // SAFETY: SCB's fixed block; only its CCR is touched, here, from
        // the boot or the UI loop, never an interrupt.
        let scb = unsafe { &*cortex_m::peripheral::SCB::PTR };
        let mut got = [0u32; 8];
        // SAFETY: FAULTMASK and CCR.BFHFNMIGN are set for eight loads of
        // one aligned word inside bank 2 (`Bank2Word`), which region 2 maps
        // `Write`, and cleared again in this block: no other code runs
        // masked. A load never programs or erases. Under them a precise bus
        // fault (a double ECC error) is ignored and the load returns.
        unsafe {
            core::arch::asm!("cpsid f", options(nostack, preserves_flags));
            scb.ccr.modify(|c| c | CCR_BFHFNMIGN);
            cortex_m::asm::dsb();
            cortex_m::asm::isb();
            for (a, x) in (w.get()..).step_by(4).zip(got.iter_mut()) {
                *x = core::ptr::read_volatile(a as *const u32);
            }
            cortex_m::asm::dsb();
            scb.ccr.modify(|c| c & !CCR_BFHFNMIGN);
            cortex_m::asm::dsb();
            cortex_m::asm::isb();
            core::arch::asm!("cpsie f", options(nostack, preserves_flags));
            // CPS isn't self-synchronising: a pended fault is taken here,
            // while SR2 still holds its DBECCERR.
            cortex_m::asm::isb();
        }
        let (ecc, corrected) = clear_ecc();
        let mut bytes = [0u8; 32];
        for (b, x) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(got) {
            *b = x.to_le_bytes();
        }
        Word {
            bytes,
            ecc,
            corrected,
        }
    }
}

impl SlotRead for Marked<'_> {
    fn word(&mut self, addr: u32) -> Word {
        let s = Slot::ALL
            .into_iter()
            .find(|s| (s.base()..=s.marker_addr()).contains(&addr))
            .expect("a guard read inside a slot");
        if self.reading != Some(s) {
            self.reading = Some(s);
            crate::dfu::set_bank2_mark(self.rtc, chimera_image::guard_marks(self.ours, s));
            // The mark lands before the read it covers.
            cortex_m::asm::dsb();
        }
        self.flash.word(addr)
    }
}
