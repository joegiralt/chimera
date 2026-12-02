// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A fake clock, card and bank 1 for the flasher's tests. Time is shared
//! microseconds (`cpu_hz` 1 MHz): every call costs some, an erase a
//! second, so the watchdog gap is measured as the chip would see it.

#![allow(dead_code, reason = "each test binary uses only some of these")]

use std::cell::Cell;
use std::rc::Rc;

use chimera_flasher::{Bar, Card, CardError, Clock, Flash, FlashPoll, Marks, PerMille};
use chimera_hal::store::{Extents, Runs};
use chimera_hal::units::{BlockCount, Cycles, Hz, Lba};
use chimera_image::bank1::{
    BANK1_BASE, BANK1_MAX, Bank1Mark, Bank1Sector, Bank1Word, FlashWordBytes, ImageCrc, SECTOR_LEN,
};
use chimera_image::crc::Crc32;
use chimera_image::flasher::{Mode, Plan};
use embedded_sdmmc::Block;

pub const CPU: Hz = Hz::new(1_000_000);

/// Shared fake time, and the watchdog's kicks in it: the clock kicks, and
/// so does the card, as the real driver's byte waits do.
#[derive(Clone, Default)]
pub struct Time {
    now: Rc<Cell<u64>>,
    last_kick: Rc<Cell<u64>>,
    worst_gap: Rc<Cell<u64>>,
}

impl Time {
    pub fn now(&self) -> u64 {
        self.now.get()
    }

    pub fn pass(&self, micros: u64) {
        self.now.set(self.now.get() + micros);
    }

    pub fn kick(&self) {
        let now = self.now();
        let gap = now - self.last_kick.get();
        self.worst_gap.set(self.worst_gap.get().max(gap));
        self.last_kick.set(now);
    }

    /// The longest stretch without a kick.
    pub fn worst_gap(&self) -> u64 {
        self.worst_gap.get()
    }
}

pub struct FakeClock {
    pub time: Time,
}

impl FakeClock {
    pub fn new(time: &Time) -> Self {
        FakeClock { time: time.clone() }
    }
}

impl Clock for FakeClock {
    fn now(&mut self) -> Cycles {
        self.time.pass(2);
        Cycles::new(self.time.now() as u32)
    }

    fn kick(&mut self) {
        self.time.kick();
    }
}

/// A file's bytes laid on a disk at its runs.
pub struct FakeCard {
    pub time: Time,
    pub disk: Vec<u8>,
    /// Device blocks that fail when read, and for how many more reads
    /// (`u32::MAX` for always).
    pub bad: Vec<(u32, u32)>,
    /// Device blocks that read once, then fail for this many more reads.
    pub late: Vec<(u32, u32)>,
    late_seen: Vec<u32>,
    pub init_fails: bool,
    pub reads: u32,
    pub inits: u32,
    /// The read with this number (from 1) fails and wedges the card: every
    /// read after it fails too, until an `init`.
    pub wedge_at: Option<u32>,
    wedged: bool,
}

/// Microseconds a block costs at 25 MHz, roughly.
const BLOCK_US: u64 = 230;

impl FakeCard {
    pub fn holding(time: &Time, file: &[u8], runs: &Extents) -> Self {
        let end = runs
            .kept()
            .iter()
            .map(|(lba, blocks)| lba.get() + blocks.get())
            .max()
            .unwrap_or(0);
        let mut disk = vec![0x5A; end as usize * 512];
        let mut block = 0usize;
        for (lba, blocks) in runs.kept() {
            for index in 0..blocks.get() as usize {
                let from = (block * 512).min(file.len());
                let to = ((block + 1) * 512).min(file.len());
                let at = (lba.get() as usize + index) * 512;
                disk[at..at + (to - from)].copy_from_slice(&file[from..to]);
                block += 1;
            }
        }
        FakeCard {
            time: time.clone(),
            disk,
            bad: Vec::new(),
            late: Vec::new(),
            late_seen: Vec::new(),
            init_fails: false,
            reads: 0,
            inits: 0,
            wedge_at: None,
            wedged: false,
        }
    }
}

impl Card for FakeCard {
    fn init(&mut self) -> Result<(), CardError> {
        self.time.pass(20_000);
        self.inits += 1;
        self.wedged = false;
        if self.init_fails {
            Err(CardError)
        } else {
            Ok(())
        }
    }

    fn read(&mut self, lba: Lba, blocks: &mut [Block]) -> Result<(), CardError> {
        let lba = lba.get();
        self.reads += 1;
        if self.wedge_at == Some(self.reads) {
            self.wedged = true;
        }
        if self.wedged {
            self.time.pass(100_000);
            return Err(CardError);
        }
        for (block, into) in (lba..).zip(blocks.iter_mut()) {
            self.time.pass(BLOCK_US);
            self.time.kick();
            if let Some(bad) = self
                .bad
                .iter_mut()
                .find(|(at, left)| *at == block && *left > 0)
            {
                bad.1 = bad.1.saturating_sub(1);
                return Err(CardError);
            }
            if let Some(late) = self.late.iter_mut().find(|(at, _)| *at == block) {
                if self.late_seen.contains(&block) && late.1 > 0 {
                    late.1 = late.1.saturating_sub(1);
                    return Err(CardError);
                }
                self.late_seen.push(block);
            }
            let at = block as usize * 512;
            into.contents
                .copy_from_slice(self.disk.get(at..at + 512).ok_or(CardError)?);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Erase(Bank1Sector),
    Program(u32),
}

#[derive(Clone, Copy, Debug)]
enum Running {
    Idle,
    Erase {
        sector: Bank1Sector,
        until: u64,
    },
    Program {
        offset: u32,
        data: [u8; 32],
        until: u64,
    },
}

/// Bank 1's firmware area. `cut` freezes it at an op index: that op is
/// torn and nothing after it lands, as when the power goes.
pub struct FakeFlash {
    pub time: Time,
    pub mem: Vec<u8>,
    pub ops: Vec<Op>,
    pub unlocked: bool,
    /// KEYR1's sequence doesn't clear LOCK.
    pub unlock_fails: bool,
    running: Running,
    pub erase_us: u64,
    pub program_us: u64,
    /// Erases of these sectors fail, the count each.
    pub erase_fails: Vec<(Bank1Sector, u32)>,
    /// Programs at these offsets fail, the count each.
    pub program_fails: Vec<(u32, u32)>,
    /// Programs at these offsets end `Done` with a bit wrong, the count
    /// each: a word that took, but not as sent.
    pub program_wrong: Vec<(u32, u32)>,
    /// Reads of these words see an ECC error, the count each.
    pub ecc: Vec<(u32, u32)>,
    pub cut: Option<usize>,
    pub snapshot: Option<Vec<u8>>,
    /// Erases of these sectors (by index) run 8 s, past the 6 s bound,
    /// the count each.
    pub slow_erases: Vec<(u32, u32)>,
    /// This sector's erase never ends: BSY stays set.
    pub stuck: Option<Bank1Sector>,
    /// A cut erase leaves the sector's first word (the vectors in S1) as
    /// it was, the rest erased: an erase pulse cut short, ECC intact.
    pub torn_keeps_head: bool,
    /// Words that read once, then read with an ECC error this many times.
    pub late_ecc: Vec<(u32, u32)>,
    /// Words that read once, then read with a bit flipped (no ECC error)
    /// this many times: flash that changed after its sector was checked.
    pub late_flip: Vec<(u32, u32)>,
    late_seen: Vec<u32>,
}

impl FakeFlash {
    pub fn holding(time: &Time, old: &[u8]) -> Self {
        let mut mem = vec![0xFF; BANK1_MAX as usize];
        mem[..old.len()].copy_from_slice(old);
        FakeFlash {
            time: time.clone(),
            mem,
            ops: Vec::new(),
            unlocked: false,
            unlock_fails: false,
            running: Running::Idle,
            erase_us: 1_000_000,
            program_us: 40,
            erase_fails: Vec::new(),
            program_fails: Vec::new(),
            program_wrong: Vec::new(),
            ecc: Vec::new(),
            cut: None,
            snapshot: None,
            slow_erases: Vec::new(),
            stuck: None,
            torn_keeps_head: false,
            late_ecc: Vec::new(),
            late_flip: Vec::new(),
            late_seen: Vec::new(),
        }
    }

    /// RM0433: FLASH_CR1 is not written while BSY or QW is set.
    fn not_busy(&self, what: &str) {
        let busy = match self.running {
            Running::Idle => false,
            Running::Erase { until, .. } | Running::Program { until, .. } => {
                self.time.now() < until
            }
        };
        assert!(!busy, "{what} while the controller is busy");
    }

    fn frozen(&self) -> bool {
        self.snapshot.is_some()
    }

    /// The op about to start is the cut one: tear it, then freeze.
    fn cutting(&mut self, op: Op) -> bool {
        if self.cut != Some(self.ops.len()) {
            self.ops.push(op);
            return false;
        }
        match op {
            Op::Erase(sector) => {
                let at = sector.offset() as usize;
                if self.torn_keeps_head {
                    self.mem[at + 32..at + SECTOR_LEN as usize].fill(0xFF);
                } else {
                    // A torn erase: half the sector erased, the rest as it was.
                    self.mem[at..at + SECTOR_LEN as usize / 2].fill(0xFF);
                }
            }
            Op::Program(offset) => {
                let at = offset as usize;
                self.mem[at..at + 32].fill(0x00);
            }
        }
        self.snapshot = Some(self.mem.clone());
        true
    }

    fn take(list: &mut [(u32, u32)], key: u32) -> bool {
        match list.iter_mut().find(|(at, left)| *at == key && *left > 0) {
            Some(hit) => {
                hit.1 -= 1;
                true
            }
            None => false,
        }
    }
}

impl Flash for FakeFlash {
    fn unlock(&mut self) -> bool {
        self.unlocked = !self.unlock_fails;
        self.unlocked
    }

    fn start_erase(&mut self, sector: Bank1Sector) {
        assert!(self.unlocked, "erase before unlock");
        self.not_busy("an erase started");
        if self.frozen() || self.cutting(Op::Erase(sector)) {
            return;
        }
        let slow = Self::take(&mut self.slow_erases, sector.index().into());
        let took = match self.stuck {
            Some(stuck) if stuck == sector => u64::MAX / 2,
            _ if slow => self.erase_us.max(8_000_000),
            _ => self.erase_us,
        };
        self.running = Running::Erase {
            sector,
            until: self.time.now() + took,
        };
    }

    fn start_program(&mut self, word: Bank1Word, data: &FlashWordBytes) {
        assert!(self.unlocked, "program before unlock");
        self.not_busy("a program started");
        let offset = word.get() - BANK1_BASE;
        if self.frozen() || self.cutting(Op::Program(offset)) {
            return;
        }
        let at = offset as usize;
        assert!(
            self.mem[at..at + 32].iter().all(|&byte| byte == 0xFF),
            "program over a word not erased at {offset:#x}"
        );
        self.running = Running::Program {
            offset,
            data: *data,
            until: self.time.now() + self.program_us,
        };
    }

    fn poll(&mut self) -> FlashPoll {
        if self.frozen() {
            return FlashPoll::Failed;
        }
        let now = self.time.now();
        match self.running {
            Running::Idle => FlashPoll::Done,
            Running::Erase { until, .. } | Running::Program { until, .. } if now < until => {
                FlashPoll::Busy
            }
            Running::Erase { sector, .. } => {
                self.running = Running::Idle;
                let failed = match self
                    .erase_fails
                    .iter_mut()
                    .find(|(failing, left)| *failing == sector && *left > 0)
                {
                    Some(hit) => {
                        hit.1 -= 1;
                        true
                    }
                    None => false,
                };
                if failed {
                    return FlashPoll::Failed;
                }
                let at = sector.offset() as usize;
                self.mem[at..at + SECTOR_LEN as usize].fill(0xFF);
                FlashPoll::Done
            }
            Running::Program { offset, data, .. } => {
                self.running = Running::Idle;
                if Self::take(&mut self.program_fails, offset) {
                    return FlashPoll::Failed;
                }
                let at = offset as usize;
                self.mem[at..at + 32].copy_from_slice(&data);
                if Self::take(&mut self.program_wrong, offset) {
                    self.mem[at] ^= 0x10;
                }
                FlashPoll::Done
            }
        }
    }

    fn finish(&mut self) {
        self.not_busy("CR1 cleared");
        self.running = Running::Idle;
    }

    fn read(&mut self, word: Bank1Word) -> Option<FlashWordBytes> {
        let offset = word.get() - BANK1_BASE;
        if Self::take(&mut self.ecc, offset) {
            return None;
        }
        let late = |list: &[(u32, u32)]| list.iter().any(|(at, _)| *at == offset);
        let mut flip = false;
        if late(&self.late_ecc) || late(&self.late_flip) {
            if self.late_seen.contains(&offset) {
                if Self::take(&mut self.late_ecc, offset) {
                    return None;
                }
                flip = Self::take(&mut self.late_flip, offset);
            } else {
                self.late_seen.push(offset);
            }
        }
        let at = offset as usize;
        let mut data: FlashWordBytes = self.mem[at..at + 32].try_into().ok()?;
        data[0] ^= u8::from(flip);
        Some(data)
    }
}

#[derive(Default)]
pub struct FakeBar {
    pub last: u16,
    pub went_back: bool,
    pub failed: bool,
}

impl Bar for FakeBar {
    fn progress(&mut self, done: PerMille) {
        self.went_back |= done.get() < self.last;
        self.last = done.get();
    }

    fn failed(&mut self) {
        self.failed = true;
    }
}

#[derive(Default)]
pub struct FakeMarks {
    pub all: Vec<Bank1Mark>,
}

impl Marks for FakeMarks {
    fn set(&mut self, mark: Bank1Mark) {
        self.all.push(mark);
    }
}

/// `len` bytes with a working vector table, the rest from `seed`.
pub fn image(len: usize, seed: u32) -> Vec<u8> {
    let mut state = seed | 1;
    let mut bytes: Vec<u8> = (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    bytes[..4].copy_from_slice(&0x2000_FF00u32.to_le_bytes());
    bytes[4..8].copy_from_slice(&(0x0802_0299u32 + (seed & 0xFFF0)).to_le_bytes());
    bytes
}

pub fn crc(bytes: &[u8]) -> ImageCrc {
    let mut crc = Crc32::new();
    crc.update(bytes);
    ImageCrc::of(&crc)
}

/// Contiguous from block 2048, or split in `pieces` scattered runs.
pub fn runs_for(len: usize, pieces: u32) -> Extents {
    let blocks = len.div_ceil(512) as u32;
    let each = blocks.div_ceil(pieces);
    let mut runs = Runs::new();
    let mut left = blocks;
    let mut lba = 2048;
    while left > 0 {
        let count = each.min(left);
        runs.push(
            Lba::new(lba),
            BlockCount::new(count).expect("a run of blocks"),
        );
        left -= count;
        lba += count + 97;
    }
    runs.finish().expect("at most 32 runs")
}

pub fn plan(mode: Mode, file: &[u8], runs: &Extents) -> Plan {
    let len = chimera_image::bank1::ImageLen::new(file.len() as u32).expect("an image length");
    Plan::new(mode, len, crc(file), CPU, Hz::new(100_000_000), *runs).expect("a plan")
}
