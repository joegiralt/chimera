// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn round_trip() {
    let mut s = MemStore::new(1);
    save(&mut s, &settings());
    let (got, note, card) = boot(&mut s);
    assert_eq!((got, note), (settings(), None));
    assert!(matches!(card, Card::Ready(_)), "{card:?}");

    // No last project is stored as none.
    let none = SystemSettings {
        last_project: None,
        ..settings()
    };
    save(&mut s, &none);
    assert_eq!(boot(&mut s).0, none);
}

#[test]
fn boot_no_card_defaults() {
    let mut s = MemStore::new(1);
    save(&mut s, &settings());
    s.eject();
    let (got, note, card) = boot(&mut s);
    assert_eq!(got, SystemSettings::DEFAULT);
    assert_eq!(note, Some(BootNote::NoCard));
    assert_eq!(card, Card::Absent);
}

#[test]
fn boot_no_file_defaults() {
    let mut s = MemStore::new(1);
    let (got, note, card) = boot(&mut s);
    assert_eq!(got, SystemSettings::DEFAULT);
    assert_eq!(note, Some(BootNote::NoFile));
    assert!(matches!(card, Card::Ready(_)), "{card:?}");
}

/// Both sides torn: the torn error, not "no file", and the defaults.
#[test]
fn boot_corrupt_defaults() {
    let mut s = MemStore::new(1);
    save(&mut s, &settings());
    save(&mut s, &settings());
    let mut a = get(&mut s, Side::A);
    let last = a.len() - 1;
    a[last] ^= 0x01;
    put(&mut s, Side::A, &a);
    let b = get(&mut s, Side::B);
    put(&mut s, Side::B, &b[..b.len() - 1]);

    let (got, note, card) = boot(&mut s);
    assert_eq!(got, SystemSettings::DEFAULT);
    assert!(
        matches!(note, Some(BootNote::Error(LoadError::File(e))) if e.is_torn()),
        "{note:?}"
    );
    assert!(matches!(card, Card::Ready(_)), "{card:?}");
}

#[test]
fn boot_pass_two_failure_keeps_defaults() {
    for (how, want) in [
        (Fail::Io, LoadError::Store(StoreError::Io)),
        (Fail::Tampered, LoadError::File(FileError::BadCrc)),
    ] {
        let mut inner = MemStore::new(1);
        save(&mut inner, &settings());
        // Pass 2 of the side pass 1 picked.
        let mut s = ReadFails::new(inner, 2, how);
        let (got, note, _) = boot(&mut s);
        assert_eq!(s.hook.reads, 2, "{how:?}");
        assert_eq!(got, SystemSettings::DEFAULT, "{how:?}");
        assert_eq!(note, Some(BootNote::Error(want)), "{how:?}");
    }
}
