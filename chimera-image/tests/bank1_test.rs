// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bank 1's self-update types and the flasher's plan (ADR 0344).

use chimera_hal::store::{Extents, Runs};
use chimera_hal::units::{BlockCount, Hz, Lba};
use chimera_image::bank1::{
    AbortWhy, BANK1_BASE, BANK1_MAX, Bank1Mark, Bank1Sector, Bank1Word, ImageCrc, ImageLen,
    VECTOR_WORD, vectors_valid,
};
use chimera_image::flasher::{
    BLOB_HEADER, BLOB_HEADER_AT, BarColours, Mode, PLAN_LEN, PanelRgb565, Plan, PullAt, blob_ok,
    seal_blob,
};
use chimera_image::regs::erase_cr1;

#[test]
fn sector_zero_has_no_name() {
    assert_eq!(Bank1Sector::ALL[0].offset(), 0);
    assert_eq!(BANK1_BASE + Bank1Sector::S7.offset(), 0x080E_0000);
    assert!(Bank1Sector::ALL.iter().all(|sector| sector.index() >= 1));
    assert_eq!(erase_cr1(0, Bank1Sector::S1) >> 8 & 7, 1);
    assert_eq!(erase_cr1(0, Bank1Sector::S7) >> 8 & 7, 7);
}

#[test]
fn words_stay_inside_the_firmware_area() {
    assert_eq!(Bank1Word::new(0x0801_FFE0), None);
    assert_eq!(Bank1Word::new(0x0810_0000), None);
    assert_eq!(Bank1Word::new(0x0802_0010), None);
    assert_eq!(
        Bank1Word::new(0x080F_FFE0).map(Bank1Word::get),
        Some(BANK1_BASE + BANK1_MAX - 32)
    );
    assert!(VECTOR_WORD.is_vectors());
    assert_eq!(Bank1Word::at(32).map(Bank1Word::get), Some(BANK1_BASE + 32));
}

#[test]
fn an_image_spans_its_sectors_from_s1() {
    let spans = |bytes| ImageLen::new(bytes).map(|len| len.sectors().count());
    assert_eq!(spans(31), None);
    assert_eq!(spans(32), Some(1));
    assert_eq!(spans(131_072), Some(1));
    assert_eq!(spans(131_073), Some(2));
    assert_eq!(spans(917_503), Some(7));
    assert_eq!(spans(917_504), None);
    let len = ImageLen::new(131_073).unwrap();
    assert_eq!(len.within(Bank1Sector::S2), 131_072..131_073);
    assert_eq!(len.within(Bank1Sector::S3), 131_073..131_073);
    assert_eq!(len.blocks().get(), 257);
}

#[test]
fn vectors_are_checked_as_the_bootloader_would_want() {
    let head = |sp: u32, reset: u32| {
        let mut head = [0u8; 8];
        head[..4].copy_from_slice(&sp.to_le_bytes());
        head[4..].copy_from_slice(&reset.to_le_bytes());
        head
    };
    assert!(vectors_valid(&head(0x2000_FF00, 0x0802_0299)));
    assert!(vectors_valid(&head(0x2408_0000, 0x080F_FFFF)));
    assert!(!vectors_valid(&[0xFF; 8]));
    assert!(!vectors_valid(&head(0x2000_FF00, 0x0802_0298)));
    assert!(!vectors_valid(&head(0x2000_FF04, 0x0802_0299)));
    assert!(!vectors_valid(&head(0x2000_FF00, 0x0801_FFFF)));
    assert!(!vectors_valid(&head(0x2000_FF00, 0x0810_0001)));
}

#[test]
fn marks_round_trip_and_strangers_read_none() {
    let all = [
        Bank1Mark::Writing,
        Bank1Mark::Done(ImageCrc::new(0x1A2B_3C4D)),
        Bank1Mark::Dry(ImageCrc::new(7)),
        Bank1Mark::Aborted(AbortWhy::Plan),
        Bank1Mark::Aborted(AbortWhy::Fault),
    ];
    for mark in all {
        assert_eq!(Bank1Mark::read(mark.word(), mark.crc_word()), Some(mark));
    }
    assert_eq!(
        Bank1Mark::Writing.crc_word(),
        0,
        "a mark without a CRC has none"
    );
    assert_eq!(Bank1Mark::read(0, 0), None);
    assert_eq!(Bank1Mark::read(0xB1A1_0499, 0), None);
    assert_eq!(Bank1Mark::read(0xB1A1_0101, 0), None);
}

/// The runs, as the store hands them; `None` past `MAX_RUNS`.
fn runs(list: &[(u32, u32)]) -> Option<Extents> {
    let mut runs = Runs::new();
    for &(lba, blocks) in list {
        runs.push(Lba::new(lba), BlockCount::new(blocks)?);
    }
    runs.finish().ok()
}

fn plan(list: &[(u32, u32)]) -> Option<Plan> {
    Plan::new(
        Mode::Install,
        ImageLen::new(1500)?,
        ImageCrc::new(0x1234_5678),
        Hz::new(480_000_000),
        Hz::new(100_000_000),
        runs(list)?,
    )
}

#[test]
fn a_plan_holds_all_of_the_files_blocks() {
    // 1500 B: three blocks; a cluster's slack past them is fine.
    assert!(plan(&[(100, 2), (900, 1)]).is_some());
    assert!(plan(&[(100, 4)]).is_some());
    assert!(plan(&[(1, 2)]).is_none());
    assert!(plan(&[]).is_none());
    assert!(plan(&[(1, 1); 33]).is_none());
}

#[test]
fn a_plan_round_trips_and_any_flipped_byte_refuses() {
    let mut original = plan(&[(7, 3), (40, 1)]).unwrap();
    original.pull = PullAt::Mid;
    let colours = BarColours {
        track: PanelRgb565(0x0841),
        fill: PanelRgb565(0x07E0),
        alert: PanelRgb565(0xF800),
        bg: PanelRgb565(0x0000),
    };
    let bytes = original.encode(colours);
    assert_eq!(Plan::decode(&bytes), Some((original, colours)));
    for index in 0..PLAN_LEN {
        let mut bad = bytes;
        bad[index] ^= 0x01;
        assert!(Plan::decode(&bad).is_none(), "byte {index}");
    }
}

#[test]
fn a_sealed_blob_checks_and_a_copy_error_does_not() {
    let mut blob = vec![0xA5u8; 1000];
    blob[BLOB_HEADER_AT..BLOB_HEADER_AT + 32].copy_from_slice(&BLOB_HEADER);
    assert!(!blob_ok(&blob));
    assert_eq!(seal_blob(&mut blob), Some(()));
    assert!(blob_ok(&blob));
    for index in [
        0,
        BLOB_HEADER_AT,
        BLOB_HEADER_AT + 12,
        BLOB_HEADER_AT + 16,
        999,
    ] {
        let mut bad = blob.clone();
        bad[index] ^= 0x80;
        assert!(!blob_ok(&bad), "byte {index}");
    }
    assert!(!blob_ok(&blob[..999]));
    assert_eq!(seal_blob(&mut [0u8; 100]), None);
    assert_eq!(seal_blob(&mut [0u8; 13_000]), None);
}
