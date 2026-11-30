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
//! The order never leaves a partial image bootable: until the vector word,
//! bootloader 1.09 finds 0xFF where it loads SP and the reset vector. (A
//! torn S1 erase that spares the vector word is the hardware's exception:
//! spec § 11 risk 9.)

use chimera_hal::units::{BlockCount, FileBlock, Lba, Millis};
use chimera_image::bank1::{
    AbortWhy, Bank1Mark, Bank1Sector, Bank1Word, BodyWord, FlashWordBytes, ImageCrc, ImageLen,
    VECTOR_WORD, VectorWord,
};
use chimera_image::crc::Crc32;
use chimera_image::flasher::{Mode, Plan, PullAt};
use chimera_image::regs::{ERASE_TIMEOUT_MS, WORD_TIMEOUT_MS};
use chimera_image::{FLASH_WORD, FLASH_WORD_LEN as WORD};
use embedded_sdmmc::Block;

use crate::clock::{Clock, Deadline, hold};

/// A card that didn't answer, or answered wrong: every caller treats them
/// alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardError;

/// The card, as device blocks.
pub trait Card {
    /// From the wake clocks and CMD0, as at power-on.
    fn init(&mut self) -> Result<(), CardError>;
    /// `blocks.len()` blocks from device block `lba`.
    fn read(&mut self, lba: Lba, blocks: &mut [Block]) -> Result<(), CardError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlashPoll {
    Busy,
    Done,
    /// An error bit in the status register.
    Failed,
}

/// Bank 1's flash controller: an op is started, polled to its end, then
/// finished (PG and SER cleared, flags cleared).
pub trait Flash {
    fn unlock(&mut self) -> bool;
    fn start_erase(&mut self, sector: Bank1Sector);
    fn start_program(&mut self, word: Bank1Word, data: &FlashWordBytes);
    fn poll(&mut self) -> FlashPoll;
    fn finish(&mut self);
    /// The word as flash holds it; `None` on an ECC error.
    fn read(&mut self, word: Bank1Word) -> Option<FlashWordBytes>;
}

/// Progress through the run, 0 to 1000.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PerMille(u16);

impl PerMille {
    pub const ZERO: PerMille = PerMille(0);
    pub const ALL: PerMille = PerMille(1000);

    /// `None` past 1000.
    pub const fn new(per_mille: u16) -> Option<Self> {
        if per_mille <= 1000 {
            Some(PerMille(per_mille))
        } else {
            None
        }
    }

    pub const fn get(self) -> u16 {
        self.0
    }

    /// `done` of `total` of the way from `self` to `to`.
    fn toward(self, to: PerMille, done: u32, total: u32) -> PerMille {
        let span = u32::from(to.0.saturating_sub(self.0));
        let at = u32::from(self.0) + span * done.min(total) / total.max(1);
        // `at` is at most `to`.
        PerMille(u16::try_from(at).unwrap_or(to.0))
    }
}

/// The install screen's progress bar.
pub trait Bar {
    fn progress(&mut self, done: PerMille);
    fn failed(&mut self);
}

/// RTC_BKP15R and 16R: the mark and its CRC.
pub trait Marks {
    fn set(&mut self, mark: Bank1Mark);
}

/// What the run reached. Every one but `Failed` ends in a reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Dry,
    Aborted(AbortWhy),
    /// Bank 1 partly written, its vectors erased (S1 erased once more if
    /// the vector word's last try left it programmed; not if the controller
    /// stuck): the bootloader menu's FLASH recovers it.
    Failed,
}

pub struct Io<'a> {
    pub card: &'a mut dyn Card,
    pub flash: &'a mut dyn Flash,
    pub bar: &'a mut dyn Bar,
    pub marks: &'a mut dyn Marks,
    pub clock: &'a mut dyn Clock,
    /// Card blocks land here before they are programmed: at least one,
    /// dividing a sector.
    pub buffer: &'a mut [Block],
}

/// Tries a sector gets: its erase, its write and its read-back.
const TRIES: usize = 3;
/// The gate's hold for a hand on the power.
const PULL: Millis = Millis::new(3_000);
/// The ops' bounds (RM0433/DS12117, as bank 2's install takes them).
const ERASE_WAIT: Millis = Millis::new(ERASE_TIMEOUT_MS);
const WORD_WAIT: Millis = Millis::new(WORD_TIMEOUT_MS);
/// The bar's stages: dry run, erases, writes, then the end.
const DRY_END: PerMille = PerMille(100);
const ERASE_END: PerMille = PerMille(300);
const WRITE_END: PerMille = PerMille(950);
const BLOCK: u32 = Block::LEN_U32;

/// The whole image's CRC read back from flash matched the plan's: the only
/// way to the vector word (`seal_vectors`).
struct Verified(());

/// A write-phase failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WriteFail {
    /// An op failed, ran out of time, or its bytes read back wrong: the
    /// sector is tried again, up to `TRIES`.
    Retry,
    /// The controller stayed busy for twice an op's bound: nothing more is
    /// started on it, and the run fails.
    Stuck,
}

struct Runner<'p, 'a> {
    plan: &'p Plan,
    io: Io<'a>,
    /// Blocks a buffer holds.
    chunk: BlockCount,
}

/// The run. The shell resets after anything but `Failed`.
pub fn run(plan: &Plan, io: Io<'_>) -> Outcome {
    let Some(chunk) = BlockCount::new(whole_u32(io.buffer.len())) else {
        // No buffer to read into: nothing can be checked, so nothing runs.
        io.marks.set(Bank1Mark::Aborted(AbortWhy::Plan));
        return Outcome::Aborted(AbortWhy::Plan);
    };
    let mut runner = Runner { plan, io, chunk };
    let head = match runner.dry() {
        Ok(head) => head,
        Err(why) => {
            runner.io.marks.set(Bank1Mark::Aborted(why));
            return Outcome::Aborted(why);
        }
    };
    if plan.mode() == Mode::Dry {
        runner.io.marks.set(Bank1Mark::Dry(plan.crc()));
        return Outcome::Dry;
    }
    if !runner.io.flash.unlock() {
        runner.io.marks.set(Bank1Mark::Aborted(AbortWhy::Flash));
        return Outcome::Aborted(AbortWhy::Flash);
    }
    runner.io.marks.set(Bank1Mark::Writing);
    match runner.write(&head) {
        Ok(()) => {
            runner.io.marks.set(Bank1Mark::Done(plan.crc()));
            Outcome::Done
        }
        Err(WriteFail::Retry | WriteFail::Stuck) => {
            runner.io.bar.failed();
            Outcome::Failed
        }
    }
}

/// `len` as a `u32`, whole: a buffer's blocks or an image's sectors.
fn whole_u32(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

/// `at` as a `usize`, whole on the chip and the host alike.
fn whole_usize(at: u32) -> usize {
    usize::try_from(at).unwrap_or(usize::MAX)
}

/// The image's flash word at `offset`, from the buffer filled from block
/// `first`: the bytes past the image's end 0xFF. `None` outside the buffer.
fn padded(
    buffer: &[Block],
    first: FileBlock,
    offset: u32,
    len: ImageLen,
) -> Option<FlashWordBytes> {
    let into = offset - first.get() * BLOCK;
    let block = &buffer.get(whole_usize(into / BLOCK))?.contents;
    let at = whole_usize(into % BLOCK);
    let mut word = [0xFF; WORD];
    let keep = whole_usize(len.get().saturating_sub(offset)).min(WORD);
    word.get_mut(..keep)?
        .copy_from_slice(block.get(at..at + keep)?);
    Some(word)
}

impl Runner<'_, '_> {
    fn progress(&mut self, from: PerMille, to: PerMille, done: u32, total: u32) {
        self.io.bar.progress(from.toward(to, done, total));
    }

    fn pull(&mut self, at: PullAt) {
        if self.plan.pull() == at {
            hold(self.io.clock, self.plan.cpu(), PULL);
        }
    }

    /// File blocks `first..first + count` (at most a buffer's) into the
    /// buffer, a read per run they cross.
    fn fill(&mut self, first: FileBlock, count: BlockCount) -> Result<(), CardError> {
        let mut landed = 0;
        for (lba, blocks) in self.plan.ext().transfers(first, count.get(), count) {
            let end = landed + whole_usize(blocks.get());
            let into = self.io.buffer.get_mut(landed..end).ok_or(CardError)?;
            self.io.card.read(lba, into)?;
            landed = end;
        }
        if landed == whole_usize(count.get()) {
            Ok(())
        } else {
            Err(CardError)
        }
    }

    /// File blocks `first..end`, a buffer at a time.
    fn chunks(
        &self,
        first: FileBlock,
        end: FileBlock,
    ) -> impl Iterator<Item = (FileBlock, BlockCount)> + use<> {
        let (chunk, end) = (self.chunk.get(), end.get());
        (first.get()..end)
            .step_by(whole_usize(chunk))
            .filter_map(move |block| {
                BlockCount::new(chunk.min(end - block)).map(|count| (FileBlock::new(block), count))
            })
    }

    /// The whole image read raw: its CRC and its checked vector word.
    fn dry(&mut self) -> Result<VectorWord, AbortWhy> {
        let len = self.plan.len();
        self.io.bar.progress(PerMille::ZERO);
        self.io.card.init().map_err(|_| AbortWhy::CardInit)?;
        let mut crc = Crc32::new();
        let mut head = [0xFF; WORD];
        let total = len.blocks().get();
        for (first, count) in self.chunks(FileBlock::new(0), FileBlock::new(total)) {
            self.fill(first, count).map_err(|_| AbortWhy::CardRead)?;
            let mut left = len.get() - first.get() * BLOCK;
            let blocks = self.io.buffer.get(..whole_usize(count.get()));
            for block in blocks.ok_or(AbortWhy::CardRead)? {
                let keep = left.min(BLOCK);
                let bytes = block.contents.get(..whole_usize(keep));
                crc.update(bytes.ok_or(AbortWhy::CardRead)?);
                left -= keep;
            }
            if first.get() == 0 {
                head = padded(self.io.buffer, first, 0, len).ok_or(AbortWhy::CardRead)?;
            }
            let read = first.get() + count.get();
            self.progress(PerMille::ZERO, DRY_END, read, total);
        }
        if ImageCrc::of(&crc) != self.plan.crc() {
            return Err(AbortWhy::Crc);
        }
        VectorWord::new(head).ok_or(AbortWhy::Vectors)
    }

    /// Polls the op just started to its end, within `wait`. One that runs
    /// out of time is waited for as long again before the controller is
    /// written: a register write under BSY could start the retry over the
    /// op still running, and its end read as the retry's.
    fn op(&mut self, wait: Millis) -> Result<(), WriteFail> {
        let end = Deadline::after(self.io.clock, self.plan.cpu(), wait);
        let got = loop {
            match self.io.flash.poll() {
                FlashPoll::Busy if end.over(self.io.clock) => break Err(WriteFail::Retry),
                FlashPoll::Busy => {}
                FlashPoll::Done => break Ok(()),
                FlashPoll::Failed => break Err(WriteFail::Retry),
            }
        };
        if got.is_err() && self.io.flash.poll() == FlashPoll::Busy {
            let settle = Deadline::after(self.io.clock, self.plan.cpu(), wait);
            while self.io.flash.poll() == FlashPoll::Busy {
                if settle.over(self.io.clock) {
                    return Err(WriteFail::Stuck);
                }
            }
        }
        self.io.flash.finish();
        got
    }

    fn erase(&mut self, sector: Bank1Sector) -> Result<(), WriteFail> {
        self.io.flash.start_erase(sector);
        self.op(ERASE_WAIT)
    }

    fn erase_retried(&mut self, sector: Bank1Sector) -> Result<(), WriteFail> {
        let mut got = Err(WriteFail::Retry);
        for _ in 0..TRIES {
            got = self.erase(sector);
            if got != Err(WriteFail::Retry) {
                break;
            }
        }
        got
    }

    /// A sector that failed, erased again, the card started over from CMD0
    /// first: a card that timed out may stay wedged until then. An init that
    /// fails shows as the next read failing.
    fn erase_again(&mut self, sector: Bank1Sector) -> Result<(), WriteFail> {
        self.io.card.init().ok();
        self.erase_retried(sector)
    }

    /// `step` until it holds, `again` before each retry: `TRIES` in all; a
    /// stuck controller ends it at once.
    fn retried(
        &mut self,
        again: impl Fn(&mut Self) -> Result<(), WriteFail>,
        step: impl Fn(&mut Self) -> Result<(), WriteFail>,
    ) -> Result<(), WriteFail> {
        let mut got = step(self);
        for _ in 1..TRIES {
            if got != Err(WriteFail::Retry) {
                break;
            }
            got = again(self).and_then(|()| step(self));
        }
        got
    }

    /// Any word but the vector table's, which only `seal_vectors` writes.
    fn program(&mut self, word: BodyWord, data: &FlashWordBytes) -> Result<(), WriteFail> {
        self.io.flash.start_program(word.get(), data);
        self.op(WORD_WAIT)
    }

    /// The vector word, last, once the image is `Verified`; read back.
    fn seal_vectors(&mut self, _: Verified, head: &VectorWord) -> Result<(), WriteFail> {
        self.io.flash.start_program(VECTOR_WORD, head.bytes());
        self.op(WORD_WAIT)?;
        if self.io.flash.read(VECTOR_WORD) == Some(*head.bytes()) {
            Ok(())
        } else {
            Err(WriteFail::Retry)
        }
    }

    fn write(&mut self, head: &VectorWord) -> Result<(), WriteFail> {
        let len = self.plan.len();
        let sectors = whole_u32(len.sectors().count());
        for (done, sector) in (1..).zip(len.sectors()) {
            self.erase_retried(sector)?;
            if sector == Bank1Sector::S1 {
                self.pull(PullAt::Erased);
            }
            self.progress(DRY_END, ERASE_END, done, sectors);
        }
        for (done, sector) in (1..).zip(len.sectors()) {
            self.retried(
                |runner| runner.erase_again(sector),
                |runner| runner.write_sector(sector),
            )?;
            if sector == Bank1Sector::S4 {
                self.pull(PullAt::Mid);
            }
            self.progress(ERASE_END, WRITE_END, done, sectors);
        }
        // The whole image's CRC, then the vector word. A mismatch, an ECC
        // error or a vector word that won't take writes S1 again first: its
        // erase leaves the vectors erased, as they were.
        let s1 = Bank1Sector::S1;
        let tail = self.retried(
            |runner| {
                runner
                    .erase_again(s1)
                    .and_then(|()| runner.write_sector(s1))
            },
            |runner| {
                let verified = runner.whole_crc(head)?;
                runner.pull(PullAt::Vectors);
                runner.seal_vectors(verified, head)
            },
        );
        let erased = Some([0xFF; WORD]);
        if tail == Err(WriteFail::Retry) && self.io.flash.read(VECTOR_WORD) != erased {
            // The last try left the vector word programmed, wrong: S1 erased
            // once more, so the bootloader meets erased vectors.
            self.erase_retried(s1).ok();
        }
        tail?;
        self.io.bar.progress(PerMille::ALL);
        Ok(())
    }

    /// One sector from the card, chunk by chunk, the vector word skipped
    /// (left erased); then read back against the card's bytes.
    fn write_sector(&mut self, sector: Bank1Sector) -> Result<(), WriteFail> {
        let len = self.plan.len();
        let bytes = len.within(sector);
        let mut card_crc = Crc32::new();
        let first = FileBlock::new(bytes.start / BLOCK);
        let end = FileBlock::new(bytes.end.div_ceil(BLOCK));
        for (block, count) in self.chunks(first, end) {
            self.fill(block, count).map_err(|_| WriteFail::Retry)?;
            let start = block.get() * BLOCK;
            let stop = (start + count.get() * BLOCK).min(len.get());
            for offset in (start..stop).step_by(WORD) {
                let data = padded(self.io.buffer, block, offset, len).ok_or(WriteFail::Retry)?;
                match BodyWord::at(offset) {
                    Some(word) => {
                        card_crc.update(&data);
                        self.program(word, &data)?;
                    }
                    // The vector word, left erased for `seal_vectors`.
                    None if offset == 0 => card_crc.update(&[0xFF; WORD]),
                    None => return Err(WriteFail::Retry),
                }
            }
        }
        let mut flash_crc = Crc32::new();
        for offset in (bytes.start..bytes.end).step_by(WORD) {
            let word = Bank1Word::at(offset).ok_or(WriteFail::Retry)?;
            flash_crc.update(&self.io.flash.read(word).ok_or(WriteFail::Retry)?);
            self.io.clock.kick();
        }
        if flash_crc.finish() == card_crc.finish() {
            Ok(())
        } else {
            Err(WriteFail::Retry)
        }
    }

    /// The image's CRC from flash, its first word taken as `head`: the
    /// plan's, or the vector word is never written.
    fn whole_crc(&mut self, head: &VectorWord) -> Result<Verified, WriteFail> {
        let len = self.plan.len().get();
        let mut crc = Crc32::new();
        crc.update(head.bytes());
        for offset in (FLASH_WORD..len).step_by(WORD) {
            let word = Bank1Word::at(offset).ok_or(WriteFail::Retry)?;
            let data = self.io.flash.read(word).ok_or(WriteFail::Retry)?;
            let keep = whole_usize(len - offset).min(WORD);
            crc.update(data.get(..keep).ok_or(WriteFail::Retry)?);
            self.io.clock.kick();
        }
        if ImageCrc::of(&crc) == self.plan.crc() {
            Ok(Verified(()))
        } else {
            Err(WriteFail::Retry)
        }
    }
}
