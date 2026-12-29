// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The stock bootloader's sector, read for `status`'s `bootloader` line
//! (ADR 0422). Bank 2's, in an S6 group (`.bank2_boot.*`): its own section,
//! so LLVM outlines none of it into bank 1 (ADR 0285), and never inlined
//! into its S4 caller. Reached from the self-update's `status`, behind
//! `BoardDoor`.

use core::fmt;
use core::ptr::with_exposed_provenance;

use chimera_image::bootloader::{Bootloader, SECTOR_BASE, SECTOR_LEN, sector_crc, write_line};
use chimera_image::regs::address;

/// `bootloader <version> crc=<hex>`, from sector 0 as it is now.
#[inline(never)]
#[unsafe(link_section = ".bank2_boot.sector0")]
pub(crate) fn write_bootloader(out: &mut dyn fmt::Write) -> fmt::Result {
    // SAFETY: the bootloader's sector of internal flash, 0x08000000 for
    // 128 KB: always mapped and readable (the MPU covers bank 2 only), and
    // nothing writes it while Chimera runs (only DFU does).
    let sector = unsafe {
        core::slice::from_raw_parts(
            with_exposed_provenance::<u8>(address(SECTOR_BASE)),
            SECTOR_LEN,
        )
    };
    write_line(Bootloader::find(sector), sector_crc(sector), out)
}
