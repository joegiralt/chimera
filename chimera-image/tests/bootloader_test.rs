// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Sector 0's bootloader by its menu title (ADR 0422), on sectors laid
//! out as the stock builds lay them.

use chimera_image::bootloader::{Bootloader, SECTOR_LEN, StockVersion, sector_crc, write_line};

/// An erased sector with `bytes` at `at`.
fn sector_with(at: usize, bytes: &[u8]) -> Vec<u8> {
    let mut sector = vec![0xFF; SECTOR_LEN];
    sector[at..at + bytes.len()].copy_from_slice(bytes);
    sector
}

/// 1.09 as read off the unit (0x0800E760): the title, its NUL, the
/// version, then the menu's next string.
#[test]
fn reads_1_09_as_laid_out() {
    let sector = sector_with(
        0xE760,
        b"pfm3 BootLoader \x001.09\x00- / + : \x00SELECT\x00",
    );
    assert_eq!(
        Bootloader::find(&sector),
        Bootloader::Stock(StockVersion::new(1, 9))
    );
}

/// The served 1.10: title at 0x0800F033, version at F044.
#[test]
fn reads_1_10_at_an_odd_address() {
    let sector = sector_with(0xF033, b"pfm3 BootLoader \x001.10\x00");
    assert_eq!(
        Bootloader::find(&sector),
        Bootloader::Stock(StockVersion::new(1, 10))
    );
}

#[test]
fn skips_alignment_padding() {
    let sector = sector_with(0x100, b"pfm3 BootLoader \x00\x00\x00\x001.11\x00");
    assert_eq!(
        Bootloader::find(&sector),
        Bootloader::Stock(StockVersion::new(1, 11))
    );
}

/// A title the compiler merged into a longer string, then the real one.
#[test]
fn a_title_with_no_version_after_it_is_skipped() {
    let real = b"pfm3 BootLoader \x001.09\x00";
    let mut sector = sector_with(0x10, b"pfm3 BootLoader X\x00");
    sector[0x400..0x400 + real.len()].copy_from_slice(real);
    assert_eq!(
        Bootloader::find(&sector),
        Bootloader::Stock(StockVersion::new(1, 9))
    );
}

/// 1.07 titled itself "Bootloader 1.07"; an erased or foreign sector has
/// no title.
#[test]
fn no_title_is_unknown() {
    for sector in [
        vec![0xFF; SECTOR_LEN],
        sector_with(0xE4E0, b"Bootloader \x001.07\x00"),
        sector_with(0x20, b"pfm3 BootLoader \x00beta\x00"),
        sector_with(
            0x20,
            b"pfm3 BootLoader \x00\x00\x00\x00\x00\x00\x00\x00\x001.10\x00",
        ),
        sector_with(0x20, b"pfm3 BootLoader \x001.100\x00"),
        sector_with(SECTOR_LEN - 17, b"pfm3 BootLoader \x00"),
    ] {
        assert_eq!(Bootloader::find(&sector), Bootloader::Unknown);
    }
}

#[test]
fn versions_parse_only_as_printed() {
    assert_eq!(StockVersion::parse(b"1.09"), Some(StockVersion::new(1, 9)));
    assert_eq!(
        StockVersion::parse(b"12.34"),
        Some(StockVersion::new(12, 34))
    );
    for bad in [
        &b"1.9"[..],
        b"1.090",
        b".09",
        b"1x09",
        b"109",
        b"1.0a",
        b"123.45",
        b"",
    ] {
        assert_eq!(StockVersion::parse(bad), None, "{bad:?}");
    }
}

/// `status`'s line, which `chimera-usb update` and the editor parse: the
/// version is the second word, as the menu prints it.
#[test]
fn the_status_line() {
    let mut line = String::new();
    write_line(
        Bootloader::Stock(StockVersion::new(1, 10)),
        0x81_16_4d_20,
        &mut line,
    )
    .unwrap();
    assert_eq!(line, "bootloader 1.10 crc=81164d20\n");
    line.clear();
    write_line(Bootloader::Unknown, 0, &mut line).unwrap();
    assert_eq!(line, "bootloader unknown crc=00000000\n");
}

/// zlib's CRC-32, so a host can check a known file padded to 128 KB.
#[test]
fn the_sector_crc_is_zlibs() {
    assert_eq!(sector_crc(b"123456789"), 0xCBF4_3926);
}
