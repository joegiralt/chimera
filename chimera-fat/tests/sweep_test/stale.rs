// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Sector D, FAT 2's copy behind FAT 1's: a file `A` whose last link only
/// FAT 1 holds (FAT 2 ends it early, its tail free), one loose cluster
/// each copy alone holds, and one both hold; `far`, lost in both outside
/// D. With `shape`, a reached cluster FAT 2 links past FAT 1 as well.
fn stale_d(kind: FsKind, shape: Option<&str>) -> (RamDisk, Layout, [u32; 6], u32) {
    let disk = match kind {
        FsKind::Fat16 => with_clusters(CLUSTERS, 0x0D0D),
        FsKind::Fat32 => fat32(0x0D0D),
    };
    let l = layout_of(&disk);
    let mut t = Tree::new(&disk);
    let mut root = t.root();
    if let Some(info) = l.fs_info() {
        // A count FSInfo trusts, for the free phase to mark unknown.
        disk.0.borrow_mut()[(PART_LBA + info) as usize][488..492].fill(0);
    }
    let a = t
        .file(&mut root, *b"A       BIN", None, (512, 1), 1, None)
        .chain;
    let b = t
        .file(&mut root, *b"B       BIN", None, (512, 1), 2, None)
        .chain;
    let only1 = t.lose(1, None)[0];
    let only2 = t.lose(1, None)[0];
    let both = t.lose(1, None)[0];
    let far = 2 + l.clusters() - 3;
    set_fat(&disk, &l, far, l.end_mark());
    let d = l.fat_block(a[0]);
    assert!(
        [a[1], b[0], b[1], only1, only2, both]
            .iter()
            .all(|&x| l.fat_block(x) == d)
    );
    assert_ne!(l.fat_block(far), d);
    let fat2 = l.fat_copies(d).nth(1).unwrap();
    {
        let mut blks = disk.0.borrow_mut();
        let f2 = &mut blks[(PART_LBA + fat2) as usize];
        l.put_entry(f2, a[0], l.end_mark());
        l.put_entry(f2, a[1], 0);
        l.put_entry(f2, only2, l.end_mark());
        l.put_entry(f2, only1, 0);
        let f1 = &mut blks[(PART_LBA + d) as usize];
        l.put_entry(f1, only2, 0);
        match shape {
            // B's last link only FAT 2 holds, its tail free in FAT 1.
            Some("tail") => {
                l.put_entry(f1, b[0], l.end_mark());
                l.put_entry(f1, b[1], 0);
            }
            // B's link only FAT 2 holds, its tail still held in FAT 1.
            Some("link") => l.put_entry(f1, b[0], l.end_mark()),
            // B's first cluster free in FAT 1: what a torn sector leaves.
            Some("free") => l.put_entry(f1, b[0], 0),
            _ => {}
        }
    }
    (disk, l, [a[0], a[1], b[0], b[1], only1, both], far)
}

/// A stale FAT 2 sector D: a reached cluster may differ only as a FAT
/// 1-first cut leaves it, FAT 1 newer, and then FAT 1 is followed, D
/// copied, and what both copies hold as lost freed; what only FAT 1 holds
/// goes at the next boot. FAT 2 linking past FAT 1 is `FatsDiffer`, with
/// nothing written.
#[test]
fn one_stale_sector_is_fat1_first_or_doubt() {
    for kind in [FsKind::Fat16, FsKind::Fat32] {
        let (disk, l, [a0, a1, b0, b1, only1, both], far) = stale_d(kind, None);
        let d = l.fat_block(a0);
        let fat2 = l.fat_copies(d).nth(1).unwrap();
        let disk = Rc::new(disk);
        let dry = sweep_on(&disk, Sweep::DryRun).unwrap();
        assert_eq!(
            (dry.lost, dry.stale, dry.healed, dry.settled()),
            (2, true, false, false),
            "{kind:?}: both and far; nothing healed dry"
        );
        let mut s = probed(&disk);
        let vol = s.mount().unwrap();
        let got = s
            .sweep(vol, Sweep::Free, OWED, &mut marks_for(&*disk))
            .unwrap();
        assert_eq!((got.lost, got.freed, got.healed), (2, 2, true), "{kind:?}");
        assert!(!got.settled(), "{kind:?}: only1 waits");
        let writes: Vec<u32> = log(&s).writes.borrow().iter().map(|&(b, _)| b).collect();
        assert_eq!(writes[0], PART_LBA + fat2, "{kind:?}: D's FAT 2 copy first");
        if let Some(info) = l.fs_info() {
            assert_eq!(writes[1], PART_LBA + info, "{kind:?}: then FSInfo");
        }
        for x in [a0, a1, b0, b1, only1] {
            assert!(holds(&l, fat_value(&disk, &l, 0, x)), "{kind:?}: {x} kept");
        }
        for x in [both, far] {
            assert_eq!(fat_value(&disk, &l, 0, x), 0, "{kind:?}: {x} freed");
        }
        // FAT 1 won the copy; what only it holds goes at the next boot.
        let next = swept(&disk);
        assert_eq!((next.freed, next.healed), (1, false), "{kind:?}: only1");
        assert!(next.settled(), "{kind:?}");
        assert_eq!(fat_value(&disk, &l, 0, only1), 0);
        assert_eq!(fat_value(&disk, &l, 1, only1), 0);
        assert!(holds(&l, fat_value(&disk, &l, 0, a1)), "{kind:?}: A's tail");

        for shape in ["tail", "link", "free"] {
            let (disk, ..) = stale_d(kind, Some(shape));
            refused(&format!("{kind:?}: B {shape}"), disk, Doubt::FatsDiffer);
        }
    }
}

/// A directory tail only FAT 2 links keeps every file in it, at this boot
/// and every later one.
#[test]
fn a_dir_tail_only_fat2_links_keeps_its_files() {
    let disk = fat32(0xD12E);
    let l = layout_of(&disk);
    let mut t = Tree::new(&disk);
    let mut root = t.root();
    let mut d = t.mkdir(&mut root, *b"HOSTDIR    ", None);
    for i in 0..14 {
        t.put(&mut d, raw(short_name(0, i), 0x20, 0, 0));
    }
    let f = t.file(
        &mut d,
        *b"TAIL    WAV",
        None,
        (3 * l.cluster_bytes(), 0),
        7,
        None,
    );
    assert_eq!(d.chain.len(), 2, "TAIL's entry sits in the second cluster");
    let s = l.fat_block(d.chain[0]);
    assert_eq!(s, l.fat_block(d.chain[1]));
    let mut blk = disk.block(PART_LBA + s);
    l.put_entry(&mut blk, d.chain[0], l.end_mark());
    l.put_entry(&mut blk, d.chain[1], 0);
    disk.0.borrow_mut()[(PART_LBA + s) as usize] = blk;
    let disk = Rc::new(disk);
    for boot in 0..3 {
        let got = sweep_on(&disk, Sweep::Free).map_err(|(d, _)| d);
        assert_eq!(got.map(|_| ()), Err(Doubt::FatsDiffer), "boot {boot}");
        for &c in &f.chain {
            assert_ne!(
                fat_value(&disk, &l, 0, c),
                0,
                "boot {boot}: TAIL's cluster {c} freed"
            );
        }
    }
}

/// A FAT 1 sector torn by a cut mid-write (its tail zeros, ones or noise,
/// FAT 2 the good copy) under a live chain: `FatsDiffer`, nothing written,
/// boot after boot. Copying it over FAT 2 would lose the only good copy.
#[test]
fn a_torn_fat1_sector_frees_nothing() {
    for kind in [FsKind::Fat16, FsKind::Fat32] {
        for tear in ["zeros", "ones", "noise"] {
            let fresh = || {
                let disk = match kind {
                    FsKind::Fat16 => with_clusters(CLUSTERS, 0x7EA2),
                    FsKind::Fat32 => fat32(0x7EA2),
                };
                let l = layout_of(&disk);
                let mut t = Tree::new(&disk);
                let mut root = t.root();
                // A chain over the whole of FAT 1's first sector.
                let per = match kind {
                    FsKind::Fat16 => 256,
                    FsKind::Fat32 => 128,
                };
                let f = t.file(&mut root, *b"LONG    WAV", None, (per * 512, 0), 5, None);
                assert!(f.chain.iter().any(|&c| l.fat_block(c) == l.fat1().start));
                t.lose(3, None);
                let mut rng = XorShift(0x7EA2);
                let mut d = disk.0.borrow_mut();
                let blk = &mut d[(PART_LBA + l.fat1().start) as usize];
                for b in &mut blk[256..] {
                    *b = match tear {
                        "zeros" => 0,
                        "ones" => 0xFF,
                        _ => rng.next() as u8,
                    };
                }
                drop(d);
                disk
            };
            let what = format!("{kind:?} {tear}");
            refused(&what, fresh(), Doubt::FatsDiffer);
            let disk = Rc::new(fresh());
            let before = blocks(&disk);
            for boot in 0..3 {
                let got = sweep_on(&disk, Sweep::Free).map_err(|(d, _)| d);
                assert_eq!(
                    got.map(|_| ()),
                    Err(Doubt::FatsDiffer),
                    "{what} boot {boot}"
                );
            }
            assert_eq!(blocks(&disk), before, "{what}: the image");
        }
    }
}

/// One run frees at most `max_lost`, two of the largest chains a cut can
/// strand: above it the free is refused, nothing written, while a dry run
/// still counts them all.
#[test]
fn a_sweep_frees_at_most_its_cap() {
    for (kind, clusters) in [(FsKind::Fat16, 20_000), (FsKind::Fat32, 66_000)] {
        let fresh = |extra: u32| {
            let disk = with_clusters(clusters, 0xCA9);
            let l = layout_of(&disk);
            let cap = max_lost(&l);
            assert_eq!(cap, 2 * ((MAX_CHAIN_BYTES).div_ceil(l.cluster_bytes()) + 1));
            let mut t = Tree::new(&disk);
            let mut root = t.root();
            t.file(&mut root, *b"KEPT    BIN", None, (2_000, 0), 1, None);
            t.lose(cap - 1 + extra, None);
            t.lose(1, None);
            (disk, cap)
        };
        let (disk, cap) = fresh(0);
        let disk = Rc::new(disk);
        assert_eq!(swept(&disk).freed, cap, "{kind:?}: the cap itself");
        let (disk, cap) = fresh(1);
        let dry = sweep_on(&Rc::new(copy(&disk)), Sweep::DryRun).unwrap();
        assert_eq!((dry.lost, dry.settled()), (cap + 1, false), "{kind:?}");
        refused(
            &format!("{kind:?}: one past"),
            disk,
            Doubt::TooMany(cap + 1),
        );
    }
}
