// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bank 1's self-update types and the flasher's plan (ADR 0344).

use chimera_hal::units::{BlockCount, Lba};
use chimera_image::bank1::{
    AbortWhy, BANK1_BASE, BANK1_MAX, Bank1Mark, Bank1Sector, Bank1Word, ImageLen, VECTOR_WORD,
    vectors_valid,
};
use chimera_image::flasher::{
    BLOB_HEADER, BLOB_HEADER_AT, BarSpec, CardFail, Mode, PLAN_LEN, Plan, PlanFail, PullAt, Run,
    blob_ok, seal_blob,
};
use chimera_image::regs::erase_cr1;

#[test]
fn sector_zero_has_no_name() {
    assert_eq!(Bank1Sector::ALL[0].addr(), 0x0802_0000);
    assert_eq!(Bank1Sector::S7.addr(), 0x080E_0000);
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
        Bank1Word::new(0x080F_FFE0).map(Bank1Word::offset),
        Some(BANK1_MAX - 32)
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
    assert_eq!(len.blocks(), 257);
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
        Bank1Mark::Done(0x1A2B_3C4D),
        Bank1Mark::Dry(7),
        Bank1Mark::Aborted(AbortWhy::Plan),
        Bank1Mark::Aborted(AbortWhy::Fault),
    ];
    for mark in all {
        assert_eq!(Bank1Mark::read(mark.word(), mark.crc()), Some(mark));
    }
    assert_eq!(Bank1Mark::Writing.crc(), 0, "a mark without a CRC has none");
    assert_eq!(Bank1Mark::read(0, 0), None);
    assert_eq!(Bank1Mark::read(0xB1A1_0499, 0), None);
    assert_eq!(Bank1Mark::read(0xB1A1_0101, 0), None);
}

/// A run of `blocks` (at least one: `BlockCount` holds no empty run).
fn run(lba: u32, blocks: u32) -> Run {
    Run {
        lba: Lba::new(lba),
        blocks: BlockCount::new(blocks).expect("a run of blocks"),
    }
}

fn plan(runs: &[Run]) -> Option<Plan> {
    Plan::new(
        Mode::Install,
        ImageLen::new(1500)?,
        0x1234_5678,
        480_000_000,
        100_000_000,
        BarSpec {
            x: 20,
            y: 260,
            width: 200,
            height: 8,
            track: 0x0841,
            fill: 0x07E0,
            alert: 0xF800,
        },
        runs,
    )
}

#[test]
fn a_plan_covers_exactly_the_files_blocks() {
    let two = [run(100, 2), run(900, 1)];
    let covered = plan(&two).unwrap();
    assert_eq!(covered.lba(0), Some(100));
    assert_eq!(covered.lba(1), Some(101));
    assert_eq!(covered.lba(2), Some(900));
    assert_eq!(covered.lba(3), None);
    assert!(plan(&[run(1, 2)]).is_none());
    assert!(plan(&[run(1, 4)]).is_none());
    assert!(plan(&[]).is_none());
    assert!(plan(&[run(1, 3), run(9, 1)]).is_none());
    assert!(plan(&[run(1, 1); 33]).is_none());
}

#[test]
fn a_plan_round_trips_and_any_flipped_byte_refuses() {
    let mut original = plan(&[run(7, 3)]).unwrap();
    original.card_fail = CardFail::Once;
    original.pull = PullAt::Mid;
    let bytes = original.encode();
    assert_eq!(Plan::decode(&bytes), Ok(original));
    for index in 0..PLAN_LEN {
        let mut bad = bytes;
        bad[index] ^= 0x01;
        assert!(Plan::decode(&bad).is_err(), "byte {index}");
    }
    let mut wrong = bytes;
    wrong[0] = b'X';
    assert_eq!(Plan::decode(&wrong), Err(PlanFail::Magic));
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
