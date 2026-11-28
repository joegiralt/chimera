// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! One flasher run (ADR 0344, spec § 5.6).
//!
//! - **Dry:** the card initialised and the whole image read raw, its
//!   CRC-32 and vector table checked. Nothing is erased yet: any failure is
//!   `Aborted`, and the reset that follows lands in the old firmware.
//! - **Write:** `Writing` marked; sector 1 erased first, so the vector
//!   table reads erased from then on; the rest erased; each sector written
//!   from the card with the vector word skipped and read back against the
//!   card's bytes (three tries a sector); the whole image's CRC from flash;
//!   then the vector word, last.
//!
//! A partial image is never bootable: until the vector word, bootloader
//! 1.09 finds 0xFF where it loads SP and the reset vector.

use chimera_fat::sd_proto::BLOCK_BYTES;
use chimera_image::bank1::{
    AbortWhy, Bank1Mark, Bank1Sector, Bank1Word, ImageLen, VECTOR_WORD, WORD_LEN, vectors_valid,
};
use chimera_image::crc::Crc32;
use chimera_image::flasher::{CardFail, FAIL_BLOCK, Mode, Plan, PullAt};
use chimera_image::regs::{ERASE_TIMEOUT_MS, WORD_TIMEOUT_MS};

use crate::clock::{Clock, Deadline, hold};

/// Why a card read failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardError {
    Init,
    Command,
    Timeout,
    Token,
    Crc,
    Stop,
    Range,
    /// The gate's injected fault.
    Injected,
}

/// The card, as device blocks.
pub trait Card {
    fn init(&mut self, clock: &mut dyn Clock) -> Result<(), CardError>;
    /// `count` blocks from device block `lba`, each handed to `sink` in
    /// order; `sink` returns `false` to stop early.
    fn read(
        &mut self,
        lba: u32,
        count: u32,
        clock: &mut dyn Clock,
        sink: &mut dyn FnMut(&[u8; BLOCK_BYTES]) -> bool,
    ) -> Result<(), CardError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlashPoll {
    Busy,
    Done,
    /// The status register's error bits.
    Errors(u32),
}

/// Bank 1's flash controller: an op is started, polled to its end, then
/// finished (PG and SER cleared, flags cleared).
pub trait Flash {
    fn unlock(&mut self) -> bool;
    fn start_erase(&mut self, sector: Bank1Sector);
    fn start_program(&mut self, word: Bank1Word, data: &[u8; 32]);
    fn poll(&mut self) -> FlashPoll;
    fn finish(&mut self);
    /// The word as flash holds it; `None` on an ECC error.
    fn read(&mut self, word: Bank1Word) -> Option<[u8; 32]>;
}

/// The install screen's progress bar.
pub trait Bar {
    fn progress(&mut self, per_mille: u16);
    fn failed(&mut self);
}

/// RTC_BKP15R and 16R (the mark and its CRC), and BKP17R's breadcrumbs.
pub trait Marks {
    fn set(&mut self, mark: Bank1Mark);
    /// Where the run is, for a gate reading a reset's cause.
    fn step(&mut self, _step: Step) {}
}

/// The run's breadcrumbs, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    CardInit = 1,
    CardReady,
    DryRead,
    Erasing,
    Writing,
    Vectors,
}

/// What the run reached. Every one but `Failed` ends in a reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Dry,
    Aborted(AbortWhy),
    /// Bank 1 partly written, its vectors erased: the bootloader menu's
    /// FLASH recovers it.
    Failed,
}

pub struct Io<'a> {
    pub card: &'a mut dyn Card,
    pub flash: &'a mut dyn Flash,
    pub bar: &'a mut dyn Bar,
    pub marks: &'a mut dyn Marks,
    pub clock: &'a mut dyn Clock,
    /// Card blocks land here before they are programmed: a whole number
    /// of blocks, dividing a sector.
    pub buffer: &'a mut [u8],
}

/// Tries a sector gets: its erase, its write and its read-back.
const TRIES: usize = 3;
/// The gate's hold for a hand on the power.
const PULL_MS: u32 = 3_000;
/// The bar's stages, in per mille: dry run, erases, writes, the end.
const DRY_END: u16 = 100;
const ERASE_END: u16 = 300;
const WRITE_END: u16 = 950;
const BLOCK: u32 = BLOCK_BYTES as u32;

/// The whole image's CRC read back from flash matched the plan's: the only
/// way to the vector word (`seal_vectors`).
struct Verified(());

/// A write-phase failure: the sector is tried again, or the run fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SectorFail;

struct Runner<'p, 'a> {
    plan: &'p Plan,
    io: Io<'a>,
    /// Blocks a buffer holds.
    chunk: u32,
    /// The gate's `Once` fault has fired.
    injected: bool,
}

/// The run. The shell resets after anything but `Failed`.
pub fn run(plan: &Plan, io: Io<'_>) -> Outcome {
    let chunk = (io.buffer.len() / BLOCK_BYTES) as u32;
    let mut runner = Runner {
        plan,
        io,
        chunk,
        injected: false,
    };
    let head = match runner.dry() {
        Ok(head) => head,
        Err(why) => {
            runner.io.marks.set(Bank1Mark::Aborted(why));
            return Outcome::Aborted(why);
        }
    };
    if plan.mode == Mode::Dry {
        runner.io.marks.set(Bank1Mark::Dry(plan.crc));
        return Outcome::Dry;
    }
    if !runner.io.flash.unlock() {
        runner.io.marks.set(Bank1Mark::Aborted(AbortWhy::Flash));
        return Outcome::Aborted(AbortWhy::Flash);
    }
    runner.io.marks.set(Bank1Mark::Writing);
    match runner.write(&head) {
        Ok(()) => {
            runner.io.marks.set(Bank1Mark::Done(plan.crc));
            Outcome::Done
        }
        Err(SectorFail) => {
            runner.io.bar.failed();
            Outcome::Failed
        }
    }
}

/// The bytes of the 32 at `offset` that are image, the rest 0xFF.
fn padded(chunk: &[u8], offset: u32, len: ImageLen) -> [u8; 32] {
    let mut word = [0xFF; 32];
    let keep = (len.get().saturating_sub(offset) as usize).min(32);
    word[..keep].copy_from_slice(&chunk[..keep]);
    word
}

impl Runner<'_, '_> {
    fn progress(&mut self, from: u16, to: u16, done: u32, total: u32) {
        let at = u32::from(from) + u32::from(to - from) * done / total.max(1);
        self.io.bar.progress(at as u16);
    }

    fn pull(&mut self, at: PullAt) {
        if self.plan.pull == at {
            hold(self.io.clock, self.plan.cpu_hz, PULL_MS);
        }
    }

    /// File blocks `first..first + count` (at most a buffer's) into the
    /// buffer, run by run; the gate's fault only while writing.
    fn fill(&mut self, first: u32, count: u32, writing: bool) -> Result<(), CardError> {
        let fault = match self.plan.card_fail {
            CardFail::Always => writing,
            CardFail::Once => writing && !self.injected,
            CardFail::None => false,
        };
        if fault && (first..first + count).contains(&FAIL_BLOCK) {
            self.injected = true;
            return Err(CardError::Injected);
        }
        let Io {
            card,
            clock,
            buffer,
            ..
        } = &mut self.io;
        let mut landed = 0usize;
        let mut run_start = 0u32;
        for run in self.plan.runs() {
            let run_end = run_start + run.blocks.get();
            let from = (first + landed as u32).max(run_start);
            let to = (first + count).min(run_end);
            if from < to {
                let mut sink = |data: &[u8; BLOCK_BYTES]| {
                    let at = landed * BLOCK_BYTES;
                    buffer[at..at + BLOCK_BYTES].copy_from_slice(data);
                    landed += 1;
                    true
                };
                card.read(
                    run.lba.get() + (from - run_start),
                    to - from,
                    *clock,
                    &mut sink,
                )?;
            }
            run_start = run_end;
        }
        if landed as u32 == count {
            Ok(())
        } else {
            Err(CardError::Range)
        }
    }

    /// The whole image read raw: its CRC and its first word.
    fn dry(&mut self) -> Result<[u8; 32], AbortWhy> {
        let len = self.plan.len;
        self.io.bar.progress(0);
        self.io.marks.step(Step::CardInit);
        self.io
            .card
            .init(self.io.clock)
            .map_err(|_| AbortWhy::CardInit)?;
        self.io.marks.step(Step::CardReady);
        let mut crc = Crc32::new();
        let mut head = [0xFF; 32];
        let total = len.blocks();
        let mut first = 0;
        while first < total {
            let count = self.chunk.min(total - first);
            self.fill(first, count, false)
                .map_err(|_| AbortWhy::CardRead)?;
            let start = first * BLOCK;
            let keep = (len.get() - start).min(count * BLOCK) as usize;
            crc.update(&self.io.buffer[..keep]);
            if first == 0 {
                head = padded(self.io.buffer, 0, len);
            }
            first += count;
            self.progress(0, DRY_END, first, total);
        }
        self.io.marks.step(Step::DryRead);
        if crc.finish() != self.plan.crc {
            return Err(AbortWhy::Crc);
        }
        let sp_and_reset: &[u8; 8] = head.first_chunk().ok_or(AbortWhy::Vectors)?;
        if !vectors_valid(sp_and_reset) {
            return Err(AbortWhy::Vectors);
        }
        Ok(head)
    }

    /// Polls the op just started to its end, within `ms`.
    fn op(&mut self, ms: u32) -> Result<(), SectorFail> {
        let end = Deadline::after_ms(self.io.clock, self.plan.cpu_hz, ms);
        let got = loop {
            match self.io.flash.poll() {
                FlashPoll::Busy if end.over(self.io.clock) => break Err(SectorFail),
                FlashPoll::Busy => {}
                FlashPoll::Done => break Ok(()),
                FlashPoll::Errors(_) => break Err(SectorFail),
            }
        };
        self.io.flash.finish();
        got
    }

    fn erase(&mut self, sector: Bank1Sector) -> Result<(), SectorFail> {
        self.io.flash.start_erase(sector);
        self.op(ERASE_TIMEOUT_MS)
    }

    fn erase_retried(&mut self, sector: Bank1Sector) -> Result<(), SectorFail> {
        if (0..TRIES).any(|_| self.erase(sector).is_ok()) {
            Ok(())
        } else {
            Err(SectorFail)
        }
    }

    /// Any word but the vector table's, which only `seal_vectors` writes.
    fn program(&mut self, word: Bank1Word, data: &[u8; 32]) -> Result<(), SectorFail> {
        if word.is_vectors() {
            return Err(SectorFail);
        }
        self.io.flash.start_program(word, data);
        self.op(WORD_TIMEOUT_MS)
    }

    /// The vector word, last, once the image is `Verified`; read back.
    fn seal_vectors(&mut self, _: Verified, head: &[u8; 32]) -> Result<(), SectorFail> {
        self.io.flash.start_program(VECTOR_WORD, head);
        self.op(WORD_TIMEOUT_MS)?;
        if self.io.flash.read(VECTOR_WORD) == Some(*head) {
            Ok(())
        } else {
            Err(SectorFail)
        }
    }

    fn write(&mut self, head: &[u8; 32]) -> Result<(), SectorFail> {
        let len = self.plan.len;
        let sectors = len.sectors().count() as u32;
        self.io.marks.step(Step::Erasing);
        for (done, sector) in len.sectors().enumerate() {
            self.erase_retried(sector)?;
            if sector == Bank1Sector::S1 {
                self.pull(PullAt::Erased);
            }
            self.progress(DRY_END, ERASE_END, done as u32 + 1, sectors);
        }
        self.io.marks.step(Step::Writing);
        for (done, sector) in len.sectors().enumerate() {
            let mut tries = 1;
            while self.write_sector(sector).is_err() {
                if tries == TRIES {
                    return Err(SectorFail);
                }
                tries += 1;
                // A card that timed out may stay wedged until it starts
                // over from CMD0: it gets that before every retry. An init
                // that fails shows as the retry's own read failing.
                let _ = self.io.card.init(self.io.clock);
                self.erase_retried(sector)?;
            }
            if sector == Bank1Sector::S4 {
                self.pull(PullAt::Mid);
            }
            self.progress(ERASE_END, WRITE_END, done as u32 + 1, sectors);
        }
        let verified = self.whole_crc(head)?;
        self.io.marks.step(Step::Vectors);
        self.pull(PullAt::Vectors);
        self.seal_vectors(verified, head)?;
        self.io.bar.progress(1000);
        Ok(())
    }

    /// One sector from the card, chunk by chunk, the vector word skipped
    /// (left erased); then read back against the card's bytes.
    fn write_sector(&mut self, sector: Bank1Sector) -> Result<(), SectorFail> {
        let len = self.plan.len;
        let bytes = len.within(sector);
        let (first, end) = (bytes.start / BLOCK, bytes.end.div_ceil(BLOCK));
        let mut card_crc = Crc32::new();
        let mut block = first;
        while block < end {
            let count = self.chunk.min(end - block);
            self.fill(block, count, true).map_err(|_| SectorFail)?;
            let start = block * BLOCK;
            let stop = (start + count * BLOCK).min(len.get());
            for offset in (start..stop).step_by(WORD_LEN as usize) {
                let Some(word) = Bank1Word::at(offset) else {
                    return Err(SectorFail);
                };
                let at = (offset - start) as usize;
                let data = padded(&self.io.buffer[at..at + 32], offset, len);
                if word.is_vectors() {
                    card_crc.update(&[0xFF; 32]);
                } else {
                    card_crc.update(&data);
                    self.program(word, &data)?;
                }
            }
            block += count;
        }
        let mut flash_crc = Crc32::new();
        for offset in (bytes.start..bytes.end).step_by(WORD_LEN as usize) {
            let word = Bank1Word::at(offset).ok_or(SectorFail)?;
            flash_crc.update(&self.io.flash.read(word).ok_or(SectorFail)?);
            self.io.clock.kick();
        }
        if flash_crc.finish() == card_crc.finish() {
            Ok(())
        } else {
            Err(SectorFail)
        }
    }

    /// The image's CRC from flash, its first word taken as `head`: the
    /// plan's, or the vector word is never written.
    fn whole_crc(&mut self, head: &[u8; 32]) -> Result<Verified, SectorFail> {
        let len = self.plan.len.get();
        let mut crc = Crc32::new();
        crc.update(head);
        for offset in (WORD_LEN..len).step_by(WORD_LEN as usize) {
            let word = Bank1Word::at(offset).ok_or(SectorFail)?;
            let data = self.io.flash.read(word).ok_or(SectorFail)?;
            let keep = ((len - offset) as usize).min(32);
            crc.update(&data[..keep]);
            self.io.clock.kick();
        }
        if crc.finish() == self.plan.crc {
            Ok(Verified(()))
        } else {
            Err(SectorFail)
        }
    }
}
