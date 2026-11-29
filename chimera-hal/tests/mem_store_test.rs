// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::store::{Dir, FileName, StoreError, Unsupported, VolumeId};
use chimera_hal::testkit::{MemStore, store_suite};

#[test]
fn mem_store_passes_suite() {
    store_suite(
        &mut || MemStore::new(1),
        &mut |s| s.swap(2),
        &mut |s| s.eject(),
        &mut |_| {},
    );
}

/// The error after `error` in a walk of every variant, `None` after the last.
/// No wildcard: a new variant fails to compile here until the walk takes it.
fn after(error: StoreError) -> Option<StoreError> {
    let id = VolumeId {
        serial: 0,
        label: [b' '; 11],
    };
    Some(match error {
        StoreError::NoCard => StoreError::Unsupported(Unsupported::Exfat),
        StoreError::Unsupported(Unsupported::Exfat) => {
            StoreError::Unsupported(Unsupported::NoPartitionTable)
        }
        StoreError::Unsupported(Unsupported::NoPartitionTable) => {
            StoreError::Unsupported(Unsupported::NotFat(0x83))
        }
        StoreError::Unsupported(Unsupported::NotFat(_)) => {
            StoreError::Unsupported(Unsupported::BadBootSector)
        }
        StoreError::Unsupported(Unsupported::BadBootSector) => {
            StoreError::Unsupported(Unsupported::FatNotMirrored)
        }
        StoreError::Unsupported(Unsupported::FatNotMirrored) => StoreError::NotFound,
        StoreError::NotFound => StoreError::Full,
        StoreError::Full => StoreError::Timeout,
        StoreError::Timeout => StoreError::VolumeChanged(id),
        StoreError::VolumeChanged(_) => StoreError::Corrupt,
        StoreError::Corrupt => StoreError::ReadOnly,
        StoreError::ReadOnly => StoreError::Io,
        StoreError::Io => StoreError::Busy,
        StoreError::Busy => StoreError::Streaming,
        StoreError::Streaming => return None,
    })
}

#[test]
fn messages() {
    assert_eq!(
        StoreError::Unsupported(Unsupported::Exfat).message(),
        "CARD IS EXFAT: FORMAT FAT32"
    );
    let all: Vec<StoreError> =
        core::iter::successors(Some(StoreError::NoCard), |&error| after(error)).collect();
    assert_eq!(all.len(), 15);
    for error in all {
        let m = error.message();
        assert!(!m.is_empty());
        assert!(
            m.bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b" :/-".contains(&b)),
            "{m}"
        );
    }
}

#[test]
fn file_names() {
    let n = |stem: &[u8], ext: &[u8]| FileName::new(Dir::Sounds, stem, ext);
    let ok = n(b"PATCH01", b"SND").unwrap();
    assert_eq!(
        (ok.dir(), ok.stem(), ok.ext()),
        (Dir::Sounds, &b"PATCH01"[..], &b"SND"[..])
    );
    assert!(n(b"12345678", b"ABC").is_some(), "full 8.3");
    assert!(
        n(b"A", b"").is_some_and(|f| f.ext().is_empty()),
        "empty extension"
    );
    assert!(n(b"abc", b"BIN").is_none(), "lowercase");
    assert!(n(b"ABC", b"bin").is_none(), "lowercase extension");
    assert!(n(b"", b"BIN").is_none(), "empty stem");
    assert!(n(b"123456789", b"BIN").is_none(), "9-byte stem");
    assert!(n(b"ABC", b"ABCD").is_none(), "4-byte extension");
    assert!(n(b"A B", b"BIN").is_none(), "space");
    assert!(n(b"A.B", b"BIN").is_none(), "dot");
}
