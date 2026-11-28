// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Slot `i` of `d`'s first block, as an absolute block and byte offset.
fn slot_at(l: &Layout, d: &tree::DirAt, i: usize) -> (usize, usize) {
    let b = l.cluster_block(d.chain[0]).unwrap();
    ((PART_LBA + b) as usize, i * 32)
}

fn root_slot(l: &Layout, i: usize) -> (usize, usize) {
    let b = match l.root() {
        Root::Fixed { first, .. } => first,
        Root::Cluster(c) => l.cluster_block(c).unwrap(),
    };
    ((PART_LBA + b) as usize, i * 32)
}

fn poke(disk: &RamDisk, (b, at): (usize, usize), bytes: &[u8]) {
    disk.0.borrow_mut()[b][at..at + bytes.len()].copy_from_slice(bytes);
}

/// A broken directory, made in a fresh `Base`.
type Shape = fn(&Base, &Layout);

/// A chain of `n` directories, each in the last, under the root.
fn nested(disk: &RamDisk, n: usize) {
    let mut t = Tree::new(disk);
    let mut d = t.root();
    for i in 0..n {
        d = t.mkdir(&mut d, short_name(0, i as u32), None);
    }
}

/// `n` directories side by side under one in the root.
fn wide(disk: &RamDisk, n: usize) {
    let mut t = Tree::new(disk);
    let mut root = t.root();
    let mut top = t.mkdir(&mut root, *b"WIDE       ", None);
    for i in 1..n {
        t.mkdir(&mut top, short_name(0, i as u32), None);
    }
}

#[test]
fn sweep_aborts_on_doubt() {
    for kind in [FsKind::Fat16, FsKind::Fat32] {
        let k = format!("{kind:?}");
        let fresh = || base(kind);
        let l = layout_of(&fresh().disk);
        let bad = l.end_mark() - 8;
        // The control: no doubt.
        let b = fresh();
        assert_eq!(
            sweep_on(&Rc::new(b.disk), Sweep::DryRun).map(|s| s.lost),
            Ok(3),
            "{k}"
        );

        // Rule 1: two sectors differ; one sends a reached cluster two ways.
        let b = fresh();
        let fat2 = l.fat_copies(l.fat1().start).nth(1).unwrap();
        poke(&b.disk, ((PART_LBA + fat2) as usize, 500), &[1]);
        poke(&b.disk, ((PART_LBA + fat2 + 1) as usize, 500), &[1]);
        refused(&format!("{k}: two sectors"), b.disk, Doubt::FatsDiffer);
        let b = fresh();
        let at = l.fat_copies(l.fat_block(b.file[0])).nth(1).unwrap();
        let mut blk = b.disk.block(PART_LBA + at);
        l.put_entry(&mut blk, b.file[0], b.other[0]);
        b.disk.0.borrow_mut()[(PART_LBA + at) as usize] = blk;
        refused(&format!("{k}: a split link"), b.disk, Doubt::FatsDiffer);

        // Rule 3, each shape.
        for v in [0, 1, bad, l.clusters() + 5] {
            let b = fresh();
            set_fat(&b.disk, &l, b.sub.start, v);
            refused(
                &format!("{k}: a dir chain to {v:#x}"),
                b.disk,
                Doubt::DirBroken,
            );
        }
        let shapes: [(&str, Shape); 11] = [
            ("no dot dot", |b, l| {
                let (blk, at) = slot_at(l, &b.sub, 1);
                poke(&b.disk, (blk, at), &[0xE5]);
            }),
            ("no dots", |b, l| {
                let (blk, _) = slot_at(l, &b.subsub, 0);
                poke(&b.disk, (blk, 0), &[0; 64]);
            }),
            ("a subdir at 0", |b, l| {
                let (blk, at) = slot_at(l, &b.sub, 3);
                poke(&b.disk, (blk, at + 26), &[0, 0]);
                poke(&b.disk, (blk, at + 20), &[0, 0]);
            }),
            ("a label with a cluster", |b, l| {
                let at = root_slot(l, 0);
                poke(&b.disk, (at.0, at.1 + 26), &[9, 0]);
            }),
            ("an LFN with a cluster", |b, l| {
                let mut e = lfn_run(b"X          ", "x")[0];
                e[26] = 7;
                poke(&b.disk, slot_at(l, &b.sub, 4), &e);
                poke(
                    &b.disk,
                    slot_at(l, &b.sub, 5),
                    &raw(*b"X          ", 0x20, 0, 0),
                );
            }),
            ("a label that is a dir", |b, l| {
                let at = root_slot(l, 0);
                poke(&b.disk, (at.0, at.1 + 11), &[0x18]);
            }),
            ("live after the end", |b, l| {
                poke(
                    &b.disk,
                    slot_at(l, &b.sub, 9),
                    &raw(*b"LATE    BIN", 0x20, 0, 0),
                );
            }),
            ("dot out of place", |b, l| {
                let dot = b.disk.block(slot_at(l, &b.sub, 0).0 as u32);
                let (blk, _) = slot_at(l, &b.sub, 0);
                poke(&b.disk, (blk, 0), &dot[32..64]);
                poke(&b.disk, (blk, 32), &dot[0..32]);
            }),
            ("dot dot naming a stranger", |b, l| {
                let (blk, at) = slot_at(l, &b.subsub, 1);
                poke(&b.disk, (blk, at + 26), &(b.file[0] as u16).to_le_bytes());
            }),
            ("dot naming a stranger", |b, l| {
                let (blk, at) = slot_at(l, &b.sub, 0);
                poke(&b.disk, (blk, at + 26), &(b.file[0] as u16).to_le_bytes());
            }),
            ("a dot in the root", |b, l| {
                poke(&b.disk, root_slot(l, 4), &raw(DOT, 0x10, 0, 0));
            }),
        ];
        for (what, shape) in shapes {
            let b = fresh();
            shape(&b, &l);
            refused(&format!("{k}: {what}"), b.disk, Doubt::DirBroken);
        }

        // Rule 4.
        let b = fresh();
        set_fat(&b.disk, &l, b.file[1], 0);
        refused(
            &format!("{k}: a file chain to a free cluster"),
            b.disk,
            Doubt::FileShort,
        );
        let b = fresh();
        set_fat(&b.disk, &l, b.file[1], l.end_mark());
        refused(
            &format!("{k}: a file chain short of its length"),
            b.disk,
            Doubt::FileShort,
        );
        let b = fresh();
        let mut t = Tree::new(&b.disk);
        let mut root = t.root();
        t.put(&mut root, raw(*b"NOCHAIN BIN", 0x20, 0, 10));
        refused(
            &format!("{k}: a length with no chain"),
            b.disk,
            Doubt::FileShort,
        );
        let b = fresh();
        let mut t = Tree::new(&b.disk);
        let mut root = t.root();
        t.put(&mut root, raw(*b"OUTSIDE BIN", 0x20, l.clusters() + 9, 10));
        refused(
            &format!("{k}: a start past the volume"),
            b.disk,
            Doubt::FileShort,
        );

        // Rule 5.
        let b = fresh();
        let mut t = Tree::new(&b.disk);
        let mut root = t.root();
        t.put(&mut root, raw(*b"TWIN    BIN", 0x20, b.other[0], 10));
        refused(
            &format!("{k}: a shared cluster"),
            b.disk,
            Doubt::CrossLinked,
        );
        let b = fresh();
        set_fat(&b.disk, &l, b.file[2], b.file[0]);
        refused(&format!("{k}: a loop"), b.disk, Doubt::CrossLinked);
        let b = fresh();
        let (blk, at) = slot_at(&l, &b.subsub, 2);
        poke(
            &b.disk,
            (blk, at),
            &raw(*b"UPAGAIN    ", 0x10, b.sub.start, 0),
        );
        refused(
            &format!("{k}: a loop to an ancestor"),
            b.disk,
            Doubt::CrossLinked,
        );

        // Rule 6.
        let d = fresh().disk;
        nested(&d, MAX_DEPTH);
        assert!(sweep_on(&Rc::new(d), Sweep::DryRun).is_ok(), "{k}: depth 8");
        let d = fresh().disk;
        nested(&d, MAX_DEPTH + 1);
        refused(&format!("{k}: depth 9"), d, Doubt::TooDeep);
        // `base` has 2 directories.
        let d = fresh().disk;
        wide(&d, MAX_DIRS - 2);
        assert!(
            sweep_on(&Rc::new(d), Sweep::DryRun).is_ok(),
            "{k}: 256 directories"
        );
        let d = fresh().disk;
        wide(&d, MAX_DIRS - 1);
        refused(&format!("{k}: 257 directories"), d, Doubt::TooDeep);

        // Rule 7: decided from the layout, with no block read past the
        // boot sector.
        let disk = Rc::new(fresh().disk);
        let mut s = probed(&disk);
        let vol = s.mount().unwrap();
        let reads = log(&s).reads.get();
        let mut marks = vec![0; (l.clusters() as usize).div_ceil(8) - 1];
        assert_eq!(
            s.sweep(vol, Sweep::Free, &mut marks).map_err(|(d, _)| d),
            Err(Doubt::NoRoom),
            "{k}"
        );
        assert_eq!(
            log(&s).reads.get() - reads,
            2,
            "{k}: the MBR and the boot sector"
        );

        // Rule 8: a swapped card.
        let disk = Rc::new(fresh().disk);
        let mut s = probed(&disk);
        let mut vol = s.mount().unwrap();
        vol.serial ^= 1;
        assert!(matches!(
            s.sweep(vol, Sweep::Free, &mut marks_for(&*disk)),
            Err((Doubt::Card(StoreError::VolumeChanged(_)), _))
        ));
    }
}
