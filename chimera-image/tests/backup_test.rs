// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The backup-register map (ADR 0422): no two owners share a register,
//! and only the DFU requests sit where stock 1.10+ zeroes every boot.

use chimera_image::backup::{BACKUP_REGS, BackupReg, StockRequest, USB_REGS_SPAN};

fn owned(reg: BackupReg) -> core::ops::Range<usize> {
    reg.index()..reg.index() + reg.span()
}

#[test]
fn no_two_share_a_register() {
    let mut owner: [Option<BackupReg>; BACKUP_REGS] = [None; BACKUP_REGS];
    for reg in BackupReg::ALL {
        assert!(owned(reg).end <= BACKUP_REGS, "{reg:?} past BKP31R");
        for index in owned(reg) {
            assert_eq!(
                owner[index], None,
                "BKP{index}R: {reg:?} and {:?}",
                owner[index]
            );
            owner[index] = Some(reg);
        }
    }
}

/// 1.10+ zeroes BKP0R and BKP1R before Chimera runs: anything that must
/// live from one boot to the next (the boot count, the self-update's
/// marks) is elsewhere.
#[test]
fn only_the_dfu_requests_are_where_stock_zeroes() {
    let zeroed: Vec<_> = BackupReg::ALL
        .into_iter()
        .filter(|reg| reg.stock_zeroes())
        .collect();
    assert_eq!(zeroed, [BackupReg::Marker, BackupReg::StockDfu]);
    assert_eq!(BackupReg::Boots.index(), 18);
}

#[test]
fn the_stock_requests_are_ixoxs() {
    assert_eq!(StockRequest::Dfu.reg().index(), 1);
    assert_eq!(StockRequest::Dfu.word(), 0x4446_5531);
    assert_eq!(StockRequest::FlashFromCard.reg().index(), 0);
    assert_eq!(StockRequest::FlashFromCard.word(), 0x5046_4D33);
}

/// The flasher and the handoff kept their registers through the move.
#[test]
fn the_self_updates_registers_stay() {
    assert_eq!(BackupReg::Intent.index(), 13);
    assert_eq!(BackupReg::Bank2Mark.index(), 14);
    assert_eq!(BackupReg::Mark.index(), 15);
    assert_eq!(BackupReg::MarkCrc.index(), 16);
    assert_eq!(BackupReg::GateCardFail.index(), 17);
    assert_eq!(owned(BackupReg::UsbRegs), 7..7 + USB_REGS_SPAN);
}
