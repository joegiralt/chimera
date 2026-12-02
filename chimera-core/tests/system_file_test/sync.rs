// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Both sides' bytes, `None` for a missing one.
fn sides<S: Store>(s: &mut S) -> [Option<Vec<u8>>; 2] {
    let v = s.mount().unwrap();
    [Side::A, Side::B].map(|side| {
        let mut c = Collect(Vec::new());
        match s.read(v, AbFile::SYSTEM.side(side), &mut c) {
            Ok(()) => Some(c.0),
            Err(StoreError::NotFound) => None,
            Err(e) => panic!("{e:?}"),
        }
    })
}

/// Enter System, then leave it: the leaving frame's verdict.
fn visit(sync: &mut SystemSync, s: &SystemSettings) -> bool {
    assert!(!sync.left_system(true, s));
    sync.left_system(false, s)
}

#[test]
fn left_system_is_the_exit_edge() {
    let mut s = MemStore::new(1);
    let (mut sync, cur, _) = SystemSync::boot(&mut Card::new(), &mut s);
    for _ in 0..3 {
        assert!(!sync.left_system(false, &cur), "out of System");
    }
    for _ in 0..3 {
        assert!(!sync.left_system(true, &cur), "in System");
    }
    assert!(sync.left_system(false, &cur), "the exit");
    assert!(!sync.left_system(false, &cur), "the next frame");
}

/// On the card it came from: a change is written, no change is not.
#[test]
fn same_card_writes_only_a_change() {
    let mut s = MemStore::new(1);
    save(&mut s, &settings());
    let mut card = Card::new();
    let (mut sync, mut cur, note) = SystemSync::boot(&mut card, &mut s);
    assert_eq!((cur, note), (settings(), None));

    let before = sides(&mut s);
    assert!(visit(&mut sync, &cur));
    assert_eq!(
        sync.on_exit(&mut card, &mut s, &mut cur, None),
        Ok(Exit::Unchanged)
    );
    assert_eq!(sides(&mut s), before, "no change, no write");

    assert!(!sync.left_system(true, &cur));
    cur.theme.bright = Bright::new(90);
    assert!(sync.left_system(false, &cur));
    assert_eq!(
        sync.on_exit(&mut card, &mut s, &mut cur, None),
        Ok(Exit::Wrote)
    );
    assert_eq!(boot(&mut s).0, cur);

    let before = sides(&mut s);
    assert!(visit(&mut sync, &cur));
    assert_eq!(
        sync.on_exit(&mut card, &mut s, &mut cur, None),
        Ok(Exit::Unchanged)
    );
    assert_eq!(
        sides(&mut s),
        before,
        "saved: the next visit writes nothing"
    );
}

/// No card at boot, then one with SYSTEM: leaving System loads it, and the
/// untouched defaults never go over it.
#[test]
fn late_card_loads_its_system() {
    let mut s = MemStore::new(1);
    save(&mut s, &settings());
    s.eject();
    let mut card = Card::new();
    let (mut sync, mut cur, note) = SystemSync::boot(&mut card, &mut s);
    assert_eq!(
        (cur, note),
        (SystemSettings::DEFAULT, Some(BootNote::NoCard))
    );

    s.insert();
    let before = sides(&mut s);
    assert!(visit(&mut sync, &cur));
    assert_eq!(
        sync.on_exit(&mut card, &mut s, &mut cur, None),
        Ok(Exit::Loaded)
    );
    assert_eq!(sides(&mut s), before, "the card's SYSTEM is untouched");
    assert_eq!(cur, settings(), "RAM holds the card's");

    // Loaded from this card: no change is no write.
    assert!(visit(&mut sync, &cur));
    assert_eq!(
        sync.on_exit(&mut card, &mut s, &mut cur, None),
        Ok(Exit::Unchanged)
    );
}

/// Loaded from card A, then a fresh card B: A's theme goes to B.
#[test]
fn swap_writes_to_the_new_card() {
    let mut s = MemStore::new(1);
    save(&mut s, &settings());
    let mut card = Card::new();
    let (mut sync, mut cur, _) = SystemSync::boot(&mut card, &mut s);

    s.swap(2);
    assert!(visit(&mut sync, &cur));
    assert_eq!(
        sync.on_exit(&mut card, &mut s, &mut cur, None),
        Ok(Exit::Wrote)
    );
    // A's last project names a file on A: B keeps its own (none).
    let on_b = SystemSettings {
        last_project: None,
        ..settings()
    };
    assert_eq!(cur, on_b);
    assert_eq!(boot(&mut s), (on_b, None, card));
}

/// A read that fails at boot leaves the defaults untouched: leaving System
/// with no change writes nothing and loads the card's SYSTEM; a change is
/// written.
#[test]
fn transient_boot_error_writes_nothing() {
    let mut inner = MemStore::new(1);
    save(&mut inner, &settings());
    let before = sides(&mut inner);
    let mut s = ReadFails::new(inner, 1, Fail::Io);
    let mut card = Card::new();
    let (mut sync, mut cur, note) = SystemSync::boot(&mut card, &mut s);
    assert_eq!(cur, SystemSettings::DEFAULT);
    assert_eq!(
        note,
        Some(BootNote::Error(LoadError::Store(StoreError::Io)))
    );

    assert!(visit(&mut sync, &cur));
    assert_eq!(
        sync.on_exit(&mut card, &mut s, &mut cur, None),
        Ok(Exit::Loaded)
    );
    assert_eq!(sides(&mut s.store), before, "nothing written");
    assert_eq!(cur, settings());

    assert!(!sync.left_system(true, &cur));
    cur.theme.black = Black::new(4);
    assert!(sync.left_system(false, &cur));
    assert_eq!(
        sync.on_exit(&mut card, &mut s, &mut cur, None),
        Ok(Exit::Wrote)
    );
    assert_eq!(boot(&mut s.store).0, cur);
}

/// The same with a card that stays bad: nothing loads and nothing is written.
#[test]
fn unreadable_card_with_untouched_defaults_writes_nothing() {
    let mut s = MemStore::new(1);
    save(&mut s, &settings());
    save(&mut s, &settings());
    for side in [Side::A, Side::B] {
        let mut f = get(&mut s, side);
        let last = f.len() - 1;
        f[last] ^= 0x01;
        put(&mut s, side, &f);
    }
    let before = sides(&mut s);
    let mut card = Card::new();
    let (mut sync, mut cur, _) = SystemSync::boot(&mut card, &mut s);
    assert!(visit(&mut sync, &cur));
    assert_eq!(
        sync.on_exit(&mut card, &mut s, &mut cur, None),
        Err(SyncError::File(FileError::BadCrc))
    );
    assert_eq!(sides(&mut s), before);
    assert_eq!(cur, SystemSettings::DEFAULT);
}

/// Case 8: a card whose SYSTEM needs newer firmware, with no header this
/// firmware reads (version 2) or with one (an unknown critical record).
/// Neither untouched defaults nor a change go over it, and RAM keeps its own.
#[test]
fn newer_firmware_system_is_never_written() {
    let f = system_file(&settings());
    let mut headerless = f.clone();
    headerless[4..6].copy_from_slice(&2u16.to_le_bytes());
    fix_crc(&mut headerless);
    let end = *record_offsets(&f).last().unwrap();
    let present = with_record(&f, end, 0x8071, &[0; 4]);
    let nnf = Err(SyncError::File(FileError::NeedsNewerFirmware));

    for (shape, bytes) in [("headerless", headerless), ("present", present)] {
        for change in [false, true] {
            let mut s = MemStore::new(1);
            put(&mut s, Side::A, &bytes);
            let before = sides(&mut s);
            let mut card = Card::new();
            let (mut sync, mut cur, note) = SystemSync::boot(&mut card, &mut s);
            assert_eq!(
                note,
                Some(BootNote::Error(LoadError::File(
                    FileError::NeedsNewerFirmware
                ))),
                "{shape}"
            );

            assert!(!sync.left_system(true, &cur));
            if change {
                cur.theme.bright = Bright::new(90);
            }
            let want = cur;
            assert!(sync.left_system(false, &cur));
            assert_eq!(
                sync.on_exit(&mut card, &mut s, &mut cur, None),
                nnf,
                "{shape} {change}"
            );
            assert_eq!(sides(&mut s), before, "{shape} {change}: written");
            assert_eq!(cur, want, "{shape} {change}: RAM changed");
            assert!(matches!(card, Card::Ready(_)), "{shape} {change}: {card:?}");
        }
    }
}

#[test]
fn no_file_boot_creates_on_first_exit() {
    let mut s = MemStore::new(1);
    let mut card = Card::new();
    let (mut sync, mut cur, note) = SystemSync::boot(&mut card, &mut s);
    assert_eq!(note, Some(BootNote::NoFile));
    assert!(visit(&mut sync, &cur));
    assert_eq!(
        sync.on_exit(&mut card, &mut s, &mut cur, None),
        Ok(Exit::Wrote)
    );
    assert_eq!(boot(&mut s), (SystemSettings::DEFAULT, None, card));
    assert!(visit(&mut sync, &cur));
    assert_eq!(
        sync.on_exit(&mut card, &mut s, &mut cur, None),
        Ok(Exit::Unchanged)
    );
}

/// SYNC is the user's too: a change to it alone touches the defaults.
#[test]
fn a_sync_change_is_a_change() {
    let mut s = MemStore::new(1);
    save(&mut s, &settings());
    s.eject();
    let mut card = Card::new();
    let (mut sync, mut cur, _) = SystemSync::boot(&mut card, &mut s);
    cur.midi.sync = SyncMode::Int;
    assert!(!sync.left_system(true, &cur));
    assert!(sync.left_system(false, &cur));
    s.insert();
    assert_eq!(
        sync.on_exit(&mut card, &mut s, &mut cur, None),
        Ok(Exit::Wrote)
    );
    assert_eq!(boot(&mut s).0.midi.sync, SyncMode::Int);
}

/// A change undone is still the user's: it goes over another card's SYSTEM.
#[test]
fn a_reverted_change_is_still_a_change() {
    let mut s = MemStore::new(1);
    save(&mut s, &settings());
    s.eject();
    let mut card = Card::new();
    let (mut sync, mut cur, _) = SystemSync::boot(&mut card, &mut s);
    assert!(!sync.left_system(true, &cur));
    cur.theme.accent = Accent::Ice;
    assert!(!sync.left_system(true, &cur));
    cur.theme.accent = SystemSettings::DEFAULT.theme.accent;
    assert!(sync.left_system(false, &cur));

    s.insert();
    assert_eq!(
        sync.on_exit(&mut card, &mut s, &mut cur, None),
        Ok(Exit::Wrote)
    );
    // The card keeps its own last project.
    let want = SystemSettings {
        last_project: settings().last_project,
        ..SystemSettings::DEFAULT
    };
    assert_eq!(boot(&mut s).0, want);
}

#[test]
fn exit_plan_table() {
    let (a, b) = (vol(1), vol(2));
    let (crc, other) = (0x1234, 0x5678);
    let cases = [
        // known on this card
        (Some((a, crc)), false, ExitPlan::Nothing),
        (Some((a, other)), false, ExitPlan::Write),
        // another card, or none known
        (Some((b, crc)), false, ExitPlan::Write),
        (None, false, ExitPlan::Write),
        (Some((b, crc)), true, ExitPlan::Load),
        (None, true, ExitPlan::Load),
    ];
    for (known, untouched, want) in cases {
        assert_eq!(
            exit_plan(known, untouched, a, crc),
            want,
            "{known:?} {untouched}"
        );
    }
}

fn vol(serial: u32) -> VolumeId {
    VolumeId {
        serial,
        label: *b"NO NAME    ",
    }
}

/// Review Focus 3: with no card, leaving System tries once, and the next
/// exit tries again.
#[test]
fn no_card_exit_tries_once() {
    let mut s = MemStore::new(1);
    let mut card = Card::new();
    let (mut sync, mut cur, note) = SystemSync::boot(&mut card, &mut s);
    assert_eq!(note, Some(BootNote::NoFile));
    s.eject();

    assert!(visit(&mut sync, &cur), "the exit edge");
    assert_eq!(
        sync.on_exit(&mut card, &mut s, &mut cur, None),
        Err(SyncError::Store(StoreError::NoCard))
    );
    assert_eq!(card, Card::Absent);
    for _ in 0..10 {
        assert!(!sync.left_system(false, &cur), "out of System");
    }
    assert!(visit(&mut sync, &cur), "the next exit");

    // The card back: that exit creates the file.
    s.insert();
    assert_eq!(
        sync.on_exit(&mut card, &mut s, &mut cur, None),
        Ok(Exit::Wrote)
    );
    assert!(matches!(card, Card::Ready(_)), "{card:?}");
    assert_eq!(boot(&mut s), (cur, None, card));
}
