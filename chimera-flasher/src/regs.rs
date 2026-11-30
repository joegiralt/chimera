// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The registers the flasher touches, by RM0433's addresses, and the one
//! place they are read and written.

use core::arch::asm;
use core::ptr::{
    read_volatile, with_exposed_provenance, with_exposed_provenance_mut, write_volatile,
};

use chimera_image::bank1::BackupReg;

/// A peripheral register's address.
pub type Reg = u32;

/// `reg` as an address: `usize` is 32 bits on this chip, and no other
/// builds this.
pub const fn address(reg: Reg) -> usize {
    usize::from_ne_bytes(reg.to_ne_bytes())
}

/// `index` as an offset from a `Reg`.
pub const fn offset(index: usize) -> Reg {
    Reg::from_ne_bytes(index.to_ne_bytes())
}

pub const DWT_CYCCNT: Reg = 0xE000_1004;
const DWT_CTRL: Reg = 0xE000_1000;
const DWT_LAR: Reg = 0xE000_1FB0;
const DEMCR: Reg = 0xE000_EDFC;
const DEMCR_TRCENA: u32 = 1 << 24;

pub mod scb {
    pub const AIRCR: super::Reg = 0xE000_ED0C;
    pub const SYSRESETREQ: u32 = 0x05FA_0004;
    pub const CCR: super::Reg = 0xE000_ED14;
    pub const BFHFNMIGN: u32 = 1 << 8;
}

/// IWDG1's key register: the refresh key.
pub mod iwdg {
    pub const KR: super::Reg = 0x5800_4800;
    pub const REFRESH: u32 = 0xAAAA;
}

/// An RTC backup register (RM0433 RTC_BKPxR, BKP0R at RTC + 0x50 on the
/// H7, as the PAC lays them out).
pub const fn backup(reg: BackupReg) -> Reg {
    const BKP0R: Reg = 0x5800_4000 + 0x50;
    BKP0R + 4 * offset(reg.index())
}

/// FLASH bank 1's registers (bank 2's are these + 0x100).
pub mod flash {
    const BASE: super::Reg = 0x5200_2000;
    pub const KEYR1: super::Reg = BASE + 0x04;
    pub const CR1: super::Reg = BASE + 0x0C;
    pub const SR1: super::Reg = BASE + 0x10;
    pub const CCR1: super::Reg = BASE + 0x14;
}

pub mod gpio {
    pub const GPIOD: super::Reg = 0x5802_0C00;
    pub const GPIOE: super::Reg = 0x5802_1000;
    pub const BSRR: super::Reg = 0x18;
}

pub mod spi {
    pub const SPI1: super::Reg = 0x4001_3000;
    pub const SPI2: super::Reg = 0x4000_3800;
    pub const CR1: super::Reg = 0x00;
    pub const CR2: super::Reg = 0x04;
    pub const CFG1: super::Reg = 0x08;
    pub const CFG2: super::Reg = 0x0C;
    pub const SR: super::Reg = 0x14;
    pub const IFCR: super::Reg = 0x18;
    pub const TXDR: super::Reg = 0x20;
    pub const RXDR: super::Reg = 0x30;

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
    // SAFETY: every `Reg` here is a fixed, word-aligned register of this
    // chip (or a bank-1 flash word), and the flasher owns the chip.
    unsafe { read_volatile(with_exposed_provenance::<u32>(address(reg))) }
}

pub fn write(reg: Reg, value: u32) {
    // SAFETY: as `read`.
    unsafe { write_volatile(with_exposed_provenance_mut(address(reg)), value) }
}

pub fn modify(reg: Reg, change: impl FnOnce(u32) -> u32) {
    write(reg, change(read(reg)));
}

/// An SPI data register a byte at a time: one 8-bit frame.
pub fn write_byte(reg: Reg, value: u8) {
    // SAFETY: as `read`; TXDR takes byte writes.
    unsafe { write_volatile(with_exposed_provenance_mut(address(reg)), value) }
}

pub fn read_byte(reg: Reg) -> u8 {
    // SAFETY: as `read`; RXDR takes byte reads.
    unsafe { read_volatile(with_exposed_provenance::<u8>(address(reg))) }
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

/// A flash word read with a double ECC error's bus fault ignored
/// (FAULTMASK and CCR.BFHFNMIGN, as the slot guard reads bank 2, ADR
/// 0272): the caller reads FLASH_SR1.DBECCERR after.
pub fn masked_read(addr: u32) -> [u8; 32] {
    modify(scb::CCR, |value| value | scb::BFHFNMIGN);
    let mut data = [0u8; 32];
    // SAFETY: FAULTMASK set around the eight word loads below, from a
    // bank-1 flash word; nothing else runs.
    unsafe { asm!("cpsid f", "dsb", "isb", options(nostack, preserves_flags)) };
    for (index, quad) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *quad = read(addr + 4 * offset(index)).to_le_bytes();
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
    const ICIALLU: Reg = 0xE000_EF50;
    const MPU_CTRL: Reg = 0xE000_ED94;
    // SAFETY: barriers only, around the cache and MPU writes.
    unsafe { asm!("dsb", "isb", options(nostack, preserves_flags)) };
    modify(scb::CCR, |value| value & !(CCR_DC | CCR_IC));
    write(ICIALLU, 0);
    write(MPU_CTRL, 0);
    // SAFETY: as above.
    unsafe { asm!("dsb", "isb", options(nostack, preserves_flags)) };
}
