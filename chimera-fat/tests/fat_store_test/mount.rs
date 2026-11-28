// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn fat16_passes_suite() {
    suite(|serial| fat16(16_384, serial));
}

#[test]
fn fat32_passes_suite() {
    suite(fat32);
}

#[test]
fn exfat_mount_is_unsupported() {
    let mut s = FatStore::new(exfat());
    assert_eq!(s.mount(), Err(StoreError::Unsupported(Unsupported::Exfat)));
}

#[test]
fn exfat_superfloppy_mount_is_unsupported() {
    let mut s = FatStore::new(exfat_superfloppy());
    assert_eq!(s.mount(), Err(StoreError::Unsupported(Unsupported::Exfat)));
}

#[test]
fn superfloppy_mount_is_unsupported() {
    let mut s = FatStore::new(superfloppy());
    assert_eq!(
        s.mount(),
        Err(StoreError::Unsupported(Unsupported::NoPartitionTable))
    );
}

/// Mirroring off: refused at mount, before anything is written.
#[test]
fn unmirrored_fat32_mount_is_unsupported() {
    let disk = Rc::new(fat32(1));
    disk.0.borrow_mut()[PART_LBA as usize][40] = 0x80;
    let mut s = probed(&disk);
    assert_eq!(
        s.mount(),
        Err(StoreError::Unsupported(Unsupported::FatNotMirrored))
    );
    assert_eq!(*log(&s).writes.borrow(), []);
}

/// Sectors per cluster 0 is refused before anything divides by it.
#[test]
fn corrupt_bpb_mount_is_unsupported() {
    let disk = fat16(16_384, 1);
    disk.0.borrow_mut()[PART_LBA as usize][13] = 0;
    let mut s = FatStore::new(disk);
    assert_eq!(
        s.mount(),
        Err(StoreError::Unsupported(Unsupported::BadBootSector))
    );
}
