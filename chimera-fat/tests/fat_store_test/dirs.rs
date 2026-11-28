// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn broken_chains_read_corrupt_and_stay_writable() {
    let (base, vol) = card();
    probed(&base)
        .write(vol, name(b"DATA"), &mut |w| w.put(&[7; 3 * 512]))
        .unwrap();
    let l = layout_of(&base);
    let first = start(&base, b"DATA    BIN");
    let bad = l.end_mark() - 8;
    let mut cases: Vec<(&str, RamDisk)> = Vec::new();
    for (what, to) in [
        ("links to a free cluster", 0),
        ("links to reserved cluster 1", 1),
        ("links past the volume", l.clusters() + 2),
        ("links to the bad mark", bad),
        ("is a 2-cycle", first),
        ("links to itself", first + 1),
    ] {
        let disk = copy(&base);
        put(&disk, first + 1, to);
        cases.push((what, disk));
    }
    let disk = copy(&base);
    let (b, at) = entry(&disk, b"DATA    BIN");
    disk.0.borrow_mut()[b as usize][at + 28..at + 32].copy_from_slice(&(5 * 512u32).to_le_bytes());
    cases.push(("is shorter than the length", disk));

    for (what, disk) in cases {
        let disk = Rc::new(disk);
        let mut s = probed(&disk);
        let mut sink = Sink::default();
        let r = s.read(vol, name(b"DATA"), &mut sink);
        assert_eq!(r, Err(StoreError::Corrupt), "the chain {what}");
        assert!(sink.0.is_empty(), "{what}: nothing reaches the sink");
        let body = pattern(3, 700);
        assert_eq!(
            s.write(vol, name(b"DATA"), &mut |w| w.put(&body)),
            Ok(700),
            "{what}"
        );
        assert_eq!(read_back(&mut s, vol, name(b"DATA")), body, "{what}");
        assert_eq!(s.delete(vol, name(b"DATA")), Ok(()), "{what}");
        assert_eq!(log(&s).reinits.get(), 0, "{what}");
        consistent(&s);
        if what.contains("bad mark") {
            assert_eq!(l.entry(&disk.block(PART_LBA + l.fat_block(bad)), bad), 0);
        }
    }

    // `/CHIMERA` is cluster 2: a loop.
    let disk = Rc::new(copy(&base));
    put(
        &disk,
        start(&disk, b"CHIMERA    "),
        start(&disk, b"CHIMERA    "),
    );
    let mut s = probed(&disk);
    assert_eq!(
        s.list(vol, Dir::Chimera, &mut |_, _| {}),
        Err(StoreError::Corrupt)
    );
    assert_eq!(
        s.write(vol, name(b"NEW"), &mut |w| w.put(b"x")),
        Err(StoreError::Corrupt)
    );
    assert_eq!(*log(&s).writes.borrow(), []);

    // FAT32's root is a chain too.
    let disk = Rc::new(fat32(1));
    let mut s = probed(&disk);
    let vol = s.mount().unwrap();
    put(&disk, 2, 0);
    assert_eq!(s.make_dir(vol, Dir::Chimera), Err(StoreError::Corrupt));
    assert_eq!(*log(&s).writes.borrow(), []);
}

/// A long-name slot of a run: its order byte and its short name's checksum.
fn lfn(order: u8, sum: u8) -> [u8; 32] {
    let mut r = raw(b"\0A\0B\0C\0D\0E\0", 0x0F);
    r[0] = order;
    r[13] = sum;
    r
}

/// `P0000001.A` in `/CHIMERA`'s second block, slot 1, after a 3-slot run
/// from the first block's last two slots.
#[test]
fn lfn_run_is_deleted_with_its_entry() {
    let file = FileName::new(Dir::Chimera, b"P0000001", b"A").unwrap();
    let sum = lfn_checksum(&ShortName::file(&file));
    for (what, run_sum, run_goes) in [("matching", sum, true), ("wrong", sum ^ 1, false)] {
        let (disk, vol) = card();
        let mut s = probed(&disk);
        // `.` and `..`, 12 files, then PAD1 and PAD2 fill the first block.
        for i in 2..14 {
            s.write(vol, name(format!("F{i}").as_bytes()), &mut |_| Ok(()))
                .unwrap();
        }
        for f in [b"PAD1", b"PAD2", b"PAD3"] {
            s.write(vol, name(f), &mut |_| Ok(())).unwrap();
        }
        s.write(vol, file, &mut |w| w.put(b"long")).unwrap();
        let slots = [
            entry(&disk, b"PAD1    BIN"),
            entry(&disk, b"PAD2    BIN"),
            entry(&disk, b"PAD3    BIN"),
        ];
        let e = entry(&disk, b"P0000001A  ");
        assert_eq!((slots[1].1, slots[2].1, e.1), (480, 0, 32));
        assert_ne!(slots[1].0, e.0, "the run crosses a block boundary");
        for f in [b"PAD1", b"PAD2", b"PAD3"] {
            s.delete(vol, name(f)).unwrap();
        }
        for (&(b, at), order) in slots.iter().zip([0x43, 0x02, 0x01]) {
            poke(&disk, b, at, &lfn(order, run_sum));
        }
        s.delete(vol, file).unwrap();
        assert_eq!(disk.block(e.0)[e.1], 0xE5, "{what}: the entry");
        for (&(b, at), order) in slots.iter().zip([0x43, 0x02, 0x01]) {
            let want = if run_goes { 0xE5 } else { order };
            assert_eq!(disk.block(b)[at], want, "{what}: the run");
        }
        consistent(&s);
    }
}

#[test]
fn wrong_kinds_are_refused() {
    let (disk, vol) = card();
    let l = layout_of(&disk);
    let dir = PART_LBA + l.cluster_block(start(&disk, b"CHIMERA    ")).unwrap();
    poke(&disk, dir, 64, &raw(b"SYSTEM  A  ", 0x10));
    let mut s = probed(&disk);
    let system = FileName::new(Dir::Chimera, b"SYSTEM", b"A").unwrap();
    assert_eq!(
        s.read(vol, system, &mut Sink::default()),
        Err(StoreError::NotFound)
    );
    assert_eq!(s.delete(vol, system), Err(StoreError::NotFound));
    assert_eq!(
        s.write(vol, system, &mut |w| w.put(b"x")),
        Err(StoreError::Corrupt)
    );
    assert_eq!(*log(&s).writes.borrow(), []);

    let disk = Rc::new(fat16(16_384, 1));
    poke(&disk, root_block(&disk), 32, &raw(b"CHIMERA    ", 0x20));
    let mut s = probed(&disk);
    let vol = s.mount().unwrap();
    assert_eq!(s.make_dir(vol, Dir::Chimera), Err(StoreError::Corrupt));
    assert_eq!(s.make_dir(vol, Dir::Projects), Err(StoreError::Corrupt));
    assert_eq!(
        s.list(vol, Dir::Chimera, &mut |_, _| {}),
        Err(StoreError::Corrupt)
    );
    assert_eq!(*log(&s).writes.borrow(), []);
}

#[test]
fn fat16_root_full_is_full() {
    let disk = Rc::new(fat16(16_384, 1));
    let Root::Fixed { first, blocks } = layout_of(&disk).root() else {
        panic!("a FAT16 root")
    };
    for i in 1..blocks as usize * 16 {
        let mut n = *b"R0000000BIN";
        n[1..8].copy_from_slice(format!("{i:07}").as_bytes());
        poke(
            &disk,
            PART_LBA + first + (i / 16) as u32,
            i % 16 * 32,
            &raw(&n, 0x20),
        );
    }
    let mut s = probed(&disk);
    let vol = s.mount().unwrap();
    assert_eq!(s.make_dir(vol, Dir::Chimera), Err(StoreError::Full));
    assert_eq!(*log(&s).writes.borrow(), []);
}
