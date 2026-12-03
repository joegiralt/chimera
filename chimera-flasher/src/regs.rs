// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The registers the flasher touches, by RM0433's addresses, and the one
//! place they are read and written.

use core::arch::asm;
use core::ptr::{
    read_volatile, with_exposed_provenance, with_exposed_provenance_mut, write_volatile,
};

use core::ops::Add;

use chimera_image::bank1::{BackupReg, Bank1Word, FlashWordBytes};
use chimera_image::regs::address;

/// A word the flasher reads or writes: a register of RM0433's map, or one of
/// a bank-1 flash word's eight (`quad`). Made only in this module, so
/// `read` and `write` reach nothing else.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Reg(u32);

/// An SPI data register, read and written a byte at a time: made only by
/// `spi`'s blocks and data offsets.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct DataReg(u32);

/// `index` as a `u32` offset: a word size other than 32 bits doesn't
/// build, as `address`.
pub const fn offset(index: usize) -> u32 {
    u32::from_ne_bytes(index.to_ne_bytes())
}

pub const DWT_CYCCNT: Reg = Reg(0xE000_1004);
const DWT_CTRL: Reg = Reg(0xE000_1000);
const DWT_LAR: Reg = Reg(0xE000_1FB0);
const DEMCR: Reg = Reg(0xE000_EDFC);
const DEMCR_TRCENA: u32 = 1 << 24;

pub mod scb {
    use super::Reg;

    pub const AIRCR: Reg = Reg(0xE000_ED0C);
    pub const SYSRESETREQ: u32 = 0x05FA_0004;
    pub const CCR: Reg = Reg(0xE000_ED14);
    pub const BFHFNMIGN: u32 = 1 << 8;
}

/// IWDG1's key register: the refresh key.
pub mod iwdg {
    use super::Reg;

    pub const KR: Reg = Reg(0x5800_4800);
    pub const REFRESH: u32 = 0xAAAA;
}

/// An RTC backup register (RM0433 RTC_BKPxR, BKP0R at RTC + 0x50 on the
/// H7, as the PAC lays them out).
pub const fn backup(reg: BackupReg) -> Reg {
    const BKP0R: u32 = 0x5800_4000 + 0x50;
    Reg(BKP0R + 4 * offset(reg.index()))
}

/// FLASH bank 1's registers (bank 2's are these + 0x100).
pub mod flash {
    use super::Reg;

    const BASE: u32 = 0x5200_2000;
    pub const KEYR1: Reg = Reg(BASE + 0x04);
    pub const CR1: Reg = Reg(BASE + 0x0C);
    pub const SR1: Reg = Reg(BASE + 0x10);
    pub const CCR1: Reg = Reg(BASE + 0x14);
}

pub mod gpio {
    use super::{Add, Reg};

    /// A GPIO port's block.
    #[derive(Clone, Copy)]
    pub struct Port(u32);
    /// A register's offset in a port's block.
    #[derive(Clone, Copy)]
    pub struct Offset(u32);

    impl Add<Offset> for Port {
        type Output = Reg;
        fn add(self, offset: Offset) -> Reg {
            Reg(self.0 + offset.0)
        }
    }

    pub const GPIOD: Port = Port(0x5802_0C00);
    pub const GPIOE: Port = Port(0x5802_1000);
    pub const BSRR: Offset = Offset(0x18);
}

pub mod spi {
    use super::{Add, DataReg, Reg};

    /// An SPI block.
    #[derive(Clone, Copy)]
    pub struct Block(u32);
    /// A register's offset in an SPI block.
    #[derive(Clone, Copy)]
    pub struct Offset(u32);

    impl Add<Offset> for Block {
        type Output = Reg;
        fn add(self, offset: Offset) -> Reg {
            Reg(self.0 + offset.0)
        }
    }

    /// A data register's offset in an SPI block: a byte a frame.
    #[derive(Clone, Copy)]
    pub struct DataOffset(u32);

    impl Add<DataOffset> for Block {
        type Output = DataReg;
        fn add(self, offset: DataOffset) -> DataReg {
            DataReg(self.0 + offset.0)
        }
    }

    pub const SPI1: Block = Block(0x4001_3000);
    pub const SPI2: Block = Block(0x4000_3800);
    pub const CR1: Offset = Offset(0x00);
    pub const CR2: Offset = Offset(0x04);
    pub const CFG1: Offset = Offset(0x08);
    pub const CFG2: Offset = Offset(0x0C);
    pub const SR: Offset = Offset(0x14);
    pub const IFCR: Offset = Offset(0x18);
    pub const TXDR: DataOffset = DataOffset(0x20);
    pub const RXDR: DataOffset = DataOffset(0x30);

    pub const SPE: u32 = 1 << 0;
    pub const CSTART: u32 = 1 << 9;
    pub const CSUSP: u32 = 1 << 10;
    pub const SSI: u32 = 1 << 12;
    pub const RXDMAEN: u32 = 1 << 14;
    pub const TXDMAEN: u32 = 1 << 15;
    pub const MBR_MASK: u32 = 7 << 28;
    pub const MASTER: u32 = 1 << 22;
    /// CFG1.DSIZE: frame bits − 1.
    pub const DSIZE_MASK: u32 = 0x1F;
    pub const DSIZE_8: u32 = 7;
    /// CFG2: full duplex (COMM 00), MSB first, software CS, mode 3.
    pub const COMM_MASK: u32 = 3 << 17;
    pub const LSBFRST: u32 = 1 << 23;
    pub const CPHA: u32 = 1 << 24;
    pub const CPOL: u32 = 1 << 25;
    pub const SSM: u32 = 1 << 26;
    pub const AFCNTR: u32 = 1 << 31;
    pub const RXP: u32 = 1 << 0;
    pub const TXP: u32 = 1 << 1;
    pub const SUSP: u32 = 1 << 11;
    pub const TXC: u32 = 1 << 12;
    /// EOTC, TXTFC, UDRC, OVRC, CRCEC, TIFREC, MODFC, TSERFC, SUSPC.
    pub const IFCR_ALL: u32 = 0xFF8;
}

pub fn read(reg: Reg) -> u32 {
    // SAFETY: a `Reg` is one of this module's fixed, word-aligned
    // registers of this chip or a word of a bank-1 flash word (`quad`),
    // and the flasher owns the chip.
    unsafe { read_volatile(with_exposed_provenance::<u32>(address(reg.0))) }
}

pub fn write(reg: Reg, value: u32) {
    // SAFETY: as `read`.
    unsafe { write_volatile(with_exposed_provenance_mut(address(reg.0)), value) }
}

pub fn modify(reg: Reg, change: impl FnOnce(u32) -> u32) {
    write(reg, change(read(reg)));
}

/// An SPI data register a byte at a time: one 8-bit frame.
pub fn write_byte(reg: DataReg, value: u8) {
    // SAFETY: an SPI block's TXDR (`spi::TXDR`), which takes byte writes;
    // the flasher owns the chip.
    unsafe { write_volatile(with_exposed_provenance_mut(address(reg.0)), value) }
}

pub fn read_byte(reg: DataReg) -> u8 {
    // SAFETY: an SPI block's RXDR (`spi::RXDR`), which takes byte reads;
    // the flasher owns the chip.
    unsafe { read_volatile(with_exposed_provenance::<u8>(address(reg.0))) }
}

/// DSB, so a flash word's eight writes are out before the poll.
pub fn barrier() {
    // SAFETY: a barrier only.
    unsafe { asm!("dsb", options(nostack, preserves_flags)) };
}

pub fn cycle_counter_on() {
    modify(DEMCR, |value| value | DEMCR_TRCENA);
    write(DWT_LAR, 0xC5AC_CE55);
    modify(DWT_CTRL, |value| value | 1);
}

/// Word `index` (0..8) of bank-1 flash word `word`.
const fn quad(word: Bank1Word, index: usize) -> Reg {
    Reg(word.get() + 4 * offset(index))
}

/// `data` written to flash word `word`, its eight words in order (FLASH_CR1
/// set up for programming by the caller).
pub fn program(word: Bank1Word, data: &FlashWordBytes) {
    for (index, bytes) in data.as_chunks::<4>().0.iter().enumerate() {
        write(quad(word, index), u32::from_le_bytes(*bytes));
    }
}

/// A flash word read with a double ECC error's bus fault ignored
/// (FAULTMASK and CCR.BFHFNMIGN, as the slot guard reads bank 2, ADR
/// 0272): the caller reads FLASH_SR1.DBECCERR after.
pub fn masked_read(word: Bank1Word) -> FlashWordBytes {
    modify(scb::CCR, |value| value | scb::BFHFNMIGN);
    let mut data = [0u8; 32];
    // SAFETY: FAULTMASK set around the eight word loads below, from a
    // bank-1 flash word; nothing else runs.
    unsafe { asm!("cpsid f", "dsb", "isb", options(nostack, preserves_flags)) };
    for (index, quad) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *quad = read(self::quad(word, index)).to_le_bytes();
    }
    // SAFETY: as above: FAULTMASK cleared once the loads are done.
    unsafe { asm!("dsb", "cpsie f", options(nostack, preserves_flags)) };
    modify(scb::CCR, |value| value & !scb::BFHFNMIGN);
    data
}

/// The D- and I-caches and the MPU off (CCR.DC and IC, MPU_CTRL), as the
/// handoff left them on: the read-back must see flash itself, not lines of
/// the old image. Dirty lines are dropped; nothing in them is wanted.
pub fn caches_and_mpu_off() {
    const CCR_DC: u32 = 1 << 16;
    const CCR_IC: u32 = 1 << 17;
    const ICIALLU: Reg = Reg(0xE000_EF50);
    const MPU_CTRL: Reg = Reg(0xE000_ED94);
    // SAFETY: barriers only, around the cache and MPU writes.
    unsafe { asm!("dsb", "isb", options(nostack, preserves_flags)) };
    modify(scb::CCR, |value| value & !(CCR_DC | CCR_IC));
    write(ICIALLU, 0);
    write(MPU_CTRL, 0);
    // SAFETY: as above.
    unsafe { asm!("dsb", "isb", options(nostack, preserves_flags)) };
}
