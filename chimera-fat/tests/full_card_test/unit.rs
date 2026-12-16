// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The unit's card bus on a simulated clock: embedded-sdmmc over an SPI
//! card that answers byte by byte, under `chimera-board`'s `SdSpi` limits.
//! A block read takes what the owner's unit measured.

use super::card::SparseDisk;
use chimera_fat::deadline::{Deadline, Over};
use chimera_fat::sd::{NCR_BYTES, Presence, drain, presence, r1_within_ncr};
use chimera_fat::sd_proto::crc16;
use chimera_fat::{BusPhase, FatStore, SdBus};
use chimera_hal::units::Millis;
use core::cell::Cell;
use core::time::Duration;
use embedded_hal::delay::DelayNs;
use embedded_hal::spi::{ErrorKind, ErrorType, Operation, SpiDevice};
use embedded_sdmmc::SdCard;
use embedded_sdmmc::sdcard::spi::AcquireOpts;
use std::collections::VecDeque;
use std::rc::Rc;

// `chimera-board`'s `SdSpi`.
const INIT_HZ: u64 = 400_000;
const FAST_HZ: u64 = 25_000_000;
const ACQUIRE_RETRIES: u32 = 3;
const ACQUIRE_MS: u64 = 1_500;
const IDLE_MS: u64 = 600;
const OP_CAP_MS: u64 = 10_000;
const BLOCK: usize = 512;
const WAKE_BYTES: usize = 10;

/// A transaction's own time, and the card's from a read's command to its
/// first byte: together with the bytes, 0.5 ms a block, the owner's unit's
/// on 0.4.1 (7,594 blocks compared in 3.9 s, 3,797 counted in 1.8 s: ADR 0410).
const TRANSACTION_NS: u64 = 1_500;
pub const ACCESS: Duration = Duration::from_micros(320);

/// The unit's time and what the card was asked for.
#[derive(Default)]
pub struct Clock {
    ns: Cell<u64>,
    pub reads: Cell<u32>,
    pub writes: Cell<u32>,
}

impl Clock {
    fn pass(&self, ns: u64) {
        self.ns.set(self.ns.get() + ns);
    }

    pub fn ms(&self) -> u64 {
        self.ns.get() / 1_000_000
    }

    /// The deadline's counter: microseconds.
    fn us(&self) -> u32 {
        (self.ns.get() / 1_000) as u32
    }
}

/// What a card does with a command that comes while it is sending a block.
/// The SD spec has it finish the block; some take the command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidBlock {
    Finishes,
    TakesCommand,
}

/// A block on its way out: nothing before `ready`, then its bytes.
struct Sending {
    ready: u64,
    bytes: VecDeque<u8>,
}

/// An SDHC card in SPI mode, a byte at a time.
struct Card {
    disk: Rc<SparseDisk>,
    clock: Rc<Clock>,
    mid_block: MidBlock,
    access: Duration,
    idle: bool,
    command: Vec<u8>,
    out: VecDeque<u8>,
    sending: Option<Sending>,
    /// The block a write was asked for, and what came of it so far.
    writing: Option<(u32, Vec<u8>)>,
}

impl Card {
    fn exchange(&mut self, mosi: u8) -> u8 {
        let starts = mosi & 0xC0 == 0x40;
        if let Some(byte) = self.out.pop_front() {
            return byte;
        }
        if let Some(sending) = &mut self.sending {
            if self.mid_block == MidBlock::Finishes || !(starts || !self.command.is_empty()) {
                if self.clock.ns.get() < sending.ready {
                    return 0xFF;
                }
                if let Some(byte) = sending.bytes.pop_front() {
                    return byte;
                }
            }
            self.sending = None;
        }
        if let Some((_, data)) = &mut self.writing {
            if !data.is_empty() || mosi == 0xFE {
                data.push(mosi);
            }
            if data.len() == 1 + BLOCK + 2 {
                self.written();
            }
            return 0xFF;
        }
        if starts || !self.command.is_empty() {
            self.command.push(mosi);
        }
        if self.command.len() == 6 {
            let command = core::mem::take(&mut self.command);
            let arg = u32::from_be_bytes([command[1], command[2], command[3], command[4]]);
            self.run(command[0] & 0x3F, arg);
        }
        0xFF
    }

    fn written(&mut self) {
        let (lba, data) = self.writing.take().unwrap();
        let block: [u8; BLOCK] = data[1..=BLOCK].try_into().unwrap();
        let whole = crc16(&block).to_be_bytes() == data[1 + BLOCK..];
        if whole {
            self.disk.put(lba, block);
            self.clock.writes.set(self.clock.writes.get() + 1);
        }
        self.out = [if whole { 0x05 } else { 0x0B }, 0, 0, 0, 0xFF].into();
    }

    fn run(&mut self, command: u8, arg: u32) {
        let r1 = u8::from(self.idle);
        self.out = match command {
            0 => {
                self.idle = true;
                vec![0x01]
            }
            8 => vec![r1, 0, 0, 0x01, 0xAA],
            41 => {
                self.idle = false;
                vec![0x00]
            }
            58 => vec![r1, 0xC0, 0xFF, 0x80, 0x00],
            13 => vec![0x00, 0x00],
            17 => {
                self.clock.reads.set(self.clock.reads.get() + 1);
                let block = self.disk.block(arg);
                let mut bytes = VecDeque::from([0xFE]);
                bytes.extend(block);
                bytes.extend(crc16(&block).to_be_bytes());
                self.sending = Some(Sending {
                    ready: self.clock.ns.get() + self.access.as_nanos() as u64,
                    bytes,
                });
                vec![0x00]
            }
            24 => {
                self.writing = Some((arg, Vec::new()));
                vec![0x00]
            }
            _ => vec![r1],
        }
        .into();
    }
}

/// `SdSpi`: the bus, its clock and the operation's deadline.
pub struct Bus {
    card: Card,
    clock: Rc<Clock>,
    phase: BusPhase,
    deadline: Deadline,
    presence: Presence,
    cap_ms: u64,
}

impl Bus {
    fn exchange(&mut self, mosi: u8) -> u8 {
        let hz = match self.phase {
            BusPhase::Acquire => INIT_HZ,
            BusPhase::Data => FAST_HZ,
        };
        self.clock.pass(8_000_000_000 / hz);
        self.card.exchange(mosi)
    }

    fn arm(&mut self, idle_ms: u64) {
        self.deadline = Deadline::arm(self.clock.us(), idle_ms * 1_000, self.cap_ms * 1_000);
    }

    fn cmd0(&mut self) -> Option<u8> {
        for byte in chimera_fat::sd::CMD0 {
            self.exchange(byte);
        }
        let answer = [0; NCR_BYTES].map(|_: u8| self.exchange(0xFF));
        r1_within_ncr(&answer)
    }

    fn tick(&mut self, moved_block: bool) -> Result<(), ErrorKind> {
        self.deadline
            .tick(self.clock.us(), moved_block)
            .map_err(|Over| ErrorKind::Other)
    }
}

impl ErrorType for Bus {
    type Error = ErrorKind;
}

impl SpiDevice<u8> for Bus {
    fn transaction(&mut self, ops: &mut [Operation<'_, u8>]) -> Result<(), ErrorKind> {
        self.tick(false)?;
        self.clock.pass(TRANSACTION_NS);
        let mut moved = 0;
        for op in ops {
            match op {
                Operation::Read(bytes) => {
                    bytes.iter_mut().for_each(|b| *b = self.exchange(0xFF));
                    moved += bytes.len();
                }
                Operation::Write(bytes) => {
                    bytes.iter().for_each(|&b| _ = self.exchange(b));
                    moved += bytes.len();
                }
                Operation::Transfer(read, write) => {
                    assert_eq!(read.len(), write.len(), "a transfer's two sides");
                    for (into, &out) in read.iter_mut().zip(*write) {
                        *into = self.exchange(out);
                    }
                    moved += read.len();
                }
                Operation::TransferInPlace(bytes) => {
                    bytes.iter_mut().for_each(|b| *b = self.exchange(*b));
                    moved += bytes.len();
                }
                Operation::DelayNs(ns) => self.clock.pass(u64::from(*ns)),
            }
        }
        if moved >= BLOCK {
            self.tick(true)?;
        }
        Ok(())
    }
}

impl SdBus for Bus {
    /// CS high: the card sees no clock.
    fn wake(&mut self) {
        self.clock.pass(WAKE_BYTES as u64 * 8_000_000_000 / INIT_HZ);
    }

    fn drain(&mut self) {
        drain(|| self.exchange(0xFF));
    }

    fn set_phase(&mut self, phase: BusPhase) {
        self.phase = phase;
    }

    fn phase(&self) -> BusPhase {
        self.phase
    }

    fn start_op(&mut self) {
        match self.phase {
            BusPhase::Data => self.arm(IDLE_MS),
            BusPhase::Acquire => {
                let (clock, start) = (self.clock.clone(), self.clock.ms());
                let mut asked = self.presence;
                let there = asked.ask(
                    || {
                        self.wake();
                        presence(|| self.cmd0())
                    },
                    |ms| clock.pass(u64::from(ms.get().get()) * 1_000_000),
                    || Millis::new((clock.ms() - start) as u32),
                );
                self.presence = asked;
                if there {
                    self.arm(ACQUIRE_MS);
                } else {
                    self.deadline = Deadline::passed();
                }
            }
        }
    }

    fn set_cap(&mut self, ms: Option<u32>) {
        self.cap_ms = ms.map_or(OP_CAP_MS, u64::from);
    }

    fn timed_out(&self) -> bool {
        self.deadline.is_over()
    }

    fn elapsed_ms(&self) -> u32 {
        (self.deadline.elapsed() / 1_000) as u32
    }
}

pub struct Delay(Rc<Clock>);

impl DelayNs for Delay {
    fn delay_ns(&mut self, ns: u32) {
        self.0.pass(u64::from(ns));
    }
}

pub type UnitStore = FatStore<SdCard<Bus, Delay>>;

/// The unit at power-on with `disk` in its slot.
pub fn power_on(disk: &Rc<SparseDisk>, mid_block: MidBlock) -> (UnitStore, Rc<Clock>) {
    power_on_slow(disk, mid_block, ACCESS)
}

/// `power_on`, the card taking `access` from a read's command to its block.
pub fn power_on_slow(
    disk: &Rc<SparseDisk>,
    mid_block: MidBlock,
    access: Duration,
) -> (UnitStore, Rc<Clock>) {
    let clock = Rc::new(Clock::default());
    let bus = Bus {
        card: Card {
            disk: disk.clone(),
            clock: clock.clone(),
            mid_block,
            access,
            idle: false,
            command: Vec::new(),
            out: VecDeque::new(),
            sending: None,
            writing: None,
        },
        clock: clock.clone(),
        phase: BusPhase::Acquire,
        deadline: Deadline::arm_transfers(0, 0),
        presence: Presence::new(),
        cap_ms: OP_CAP_MS,
    };
    let opts = AcquireOpts {
        use_crc: true,
        acquire_retries: ACQUIRE_RETRIES,
    };
    let card = SdCard::new_with_options(bus, Delay(clock.clone()), opts);
    (FatStore::new(card), clock)
}
