// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The RTC backup registers (RTC_BKP0R..31R) and who owns each (ADR 0422):
//! Chimera's boot record and handoffs, and the two the stock bootloader
//! 1.10+ reads and zeroes on every boot before it starts the app. Every
//! side names a register through `BackupReg`, never by number.

/// One of Chimera's backup registers, or a span of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupReg {
    /// BKP0R: `DFU_MAGIC`, Chimera's own DFU request, which Chimera's
    /// boot takes behind 1.09. Stock 1.10+ keeps its card-flash request
    /// here (`StockRequest::FlashFromCard`) and zeroes it every boot.
    Marker,
    /// BKP1R: the stock bootloader's own DFU request
    /// (`StockRequest::Dfu`), written beside `Marker`. 1.10+ takes it and
    /// enters ROM DFU before Chimera runs; 1.09 leaves it for Chimera's boot.
    StockDfu,
    /// Who wrote the last DFU request: `FROM_MENU` or `FROM_CONSOLE`.
    From,
    /// RCC_RSR at the last jump into the ROM loader.
    JumpRsr,
    /// The `BootStage` reached so far.
    Stage,
    /// The last boot's `UsbState`.
    Usb,
    /// The last boot's `UsbStep`.
    UsbStep,
    /// `UsbRegs::words`, `USB_REGS_SPAN` of them from here.
    UsbRegs,
    /// `SOFT_INTENT` before a firmware reset, cleared every boot.
    Intent,
    /// Bank 2's mark: `BANK2_BAD`, `BANK2_INSTALLING` or a slot mark.
    Bank2Mark,
    /// The flasher's `Bank1Mark`.
    Mark,
    /// The mark's CRC.
    MarkCrc,
    /// A gate build's armed card fault (`GateCardFail`), written by its
    /// handoff and read once by its flasher; nothing else reads it.
    GateCardFail,
    /// The boot count, up by one every boot: 0 before it is a fresh backup
    /// domain, a power-on (`ResetCause::infer`). Off BKP1R since 0.4.2:
    /// 1.10+ zeroes that one every boot.
    Boots,
}

/// The words `BackupReg::UsbRegs` spans.
pub const USB_REGS_SPAN: usize = 6;

impl BackupReg {
    pub const ALL: [BackupReg; 14] = [
        BackupReg::Marker,
        BackupReg::StockDfu,
        BackupReg::From,
        BackupReg::JumpRsr,
        BackupReg::Stage,
        BackupReg::Usb,
        BackupReg::UsbStep,
        BackupReg::UsbRegs,
        BackupReg::Intent,
        BackupReg::Bank2Mark,
        BackupReg::Mark,
        BackupReg::MarkCrc,
        BackupReg::GateCardFail,
        BackupReg::Boots,
    ];

    /// Its first RTC_BKPxR.
    pub const fn index(self) -> usize {
        match self {
            BackupReg::Marker => 0,
            BackupReg::StockDfu => 1,
            BackupReg::From => 2,
            BackupReg::JumpRsr => 3,
            BackupReg::Stage => 4,
            BackupReg::Usb => 5,
            BackupReg::UsbStep => 6,
            BackupReg::UsbRegs => 7,
            BackupReg::Intent => 13,
            BackupReg::Bank2Mark => 14,
            BackupReg::Mark => 15,
            BackupReg::MarkCrc => 16,
            BackupReg::GateCardFail => 17,
            BackupReg::Boots => 18,
        }
    }

    /// How many registers it holds.
    pub const fn span(self) -> usize {
        match self {
            BackupReg::UsbRegs => USB_REGS_SPAN,
            BackupReg::Marker
            | BackupReg::StockDfu
            | BackupReg::From
            | BackupReg::JumpRsr
            | BackupReg::Stage
            | BackupReg::Usb
            | BackupReg::UsbStep
            | BackupReg::Intent
            | BackupReg::Bank2Mark
            | BackupReg::Mark
            | BackupReg::MarkCrc
            | BackupReg::GateCardFail
            | BackupReg::Boots => 1,
        }
    }

    /// Stock bootloader 1.10+ zeroes it on every boot.
    pub const fn stock_zeroes(self) -> bool {
        self.index() < STOCK_ZEROED
    }
}

/// Stock bootloader 1.10+ reads and zeroes the registers below this on
/// every boot, before it starts the app: BKP0R and BKP1R (Ixox/preenfm3 V2.00,
/// `preen_lib/include/FirmwareUpdate.h`). 1.09 touches none.
const STOCK_ZEROED: usize = 2;

/// RTC_BKPxR count on the STM32H7 (RM0433 § RTC).
pub const BACKUP_REGS: usize = 32;

/// A request the stock bootloader 1.10+ takes from its register at boot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StockRequest {
    /// "DFU1" in BKP1R: straight into ST's ROM DFU loader.
    Dfu,
    /// "PFM3" in BKP0R: flash 0:/FIRMWARE.BIN from the card. Chimera
    /// never writes it.
    FlashFromCard,
}

impl StockRequest {
    pub const fn reg(self) -> BackupReg {
        match self {
            StockRequest::Dfu => BackupReg::StockDfu,
            StockRequest::FlashFromCard => BackupReg::Marker,
        }
    }

    /// `PFM3_DFU_REQUEST_MAGIC`, `PFM3_FIRMWARE_UPDATE_MAGIC`.
    pub const fn word(self) -> u32 {
        match self {
            StockRequest::Dfu => u32::from_be_bytes(*b"DFU1"),
            StockRequest::FlashFromCard => u32::from_be_bytes(*b"PFM3"),
        }
    }
}
