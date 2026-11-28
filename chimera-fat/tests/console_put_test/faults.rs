// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The blocks a put of `body` writes on `base`, in order.
fn put_writes(base: &RamDisk, body: &[u8]) -> Vec<u32> {
    let disk = Rc::new(copy(base));
    let mut s: Probed<RamDisk> = probed(&disk);
    assert_eq!(
        ask(&mut s, &put_line(PATH, body), &lines(body)),
        "READY\nOK\n"
    );
    log(&s).writes.borrow().iter().map(|&(b, _)| b).collect()
}

/// A device error at each block a put writes, the card still powered: the
/// put fails, the old pair loads, and the chains it left unheld are freed,
/// at once or by the next change when the card refused the FAT write.
#[test]
fn a_device_error_at_any_write_loses_nothing() {
    let base = cut_base();
    let body = big_project_bytes("AVRIL 14", 1);
    let blocks = put_writes(&base, &body);
    assert!(blocks.len() > 20);
    // The directory block holding A's entry: an entry write that fails
    // keeps its chain (private #360), the one leak allowed.
    let entry_block = fat_check(&base).entry(b"P0000014A  ").unwrap().block;
    for (k, &block) in blocks.iter().enumerate() {
        let what = format!("write {k} of {} (block {block})", blocks.len());
        let disk = Rc::new(copy(&base));
        let mut s: Probed<RamDisk> = probed(&disk);
        log(&s).fail_write.set(Some(block));
        let (said, unread) = ask_on(&mut s, &put_line(PATH, &body), &lines(&body), 0);
        assert!(said.starts_with("READY\nERR put: "), "{what}: {said}");
        assert_eq!(unread, 0, "{what}: drained");
        log(&s).fail_write.set(None);
        // A chain the card refused to free, and a FAT 2 sector it missed,
        // wait for the next change, as any save would make.
        let vol = s.mount().unwrap();
        let next = FileName::new(Dir::Chimera, b"NEXT", b"BIN").unwrap();
        s.write(vol, next, &mut |w| w.put(b"x")).unwrap();
        let r = fat_check(&disk);
        assert!(
            r.cross_linked.is_empty() && r.short.is_empty(),
            "{what}: {r:?}"
        );
        assert!(r.fats_differ.is_empty(), "{what}: {r:?}");
        if block == entry_block {
            assert!(
                r.lost.len() <= body.len().div_ceil(512),
                "{what}: lost {:?}",
                r.lost
            );
        } else {
            assert!(r.lost.is_empty(), "{what}: lost {:?}", r.lost);
        }
        assert_eq!(
            loads(&mut s),
            Some(("OLD".into(), Generation::new(6))),
            "{what}"
        );
    }
}

/// A card that takes a block then errs, at each block a put writes: the
/// put may fail, but whatever the card holds, no two files ever share a
/// cluster, through the next writes and a put that lands.
#[test]
fn a_write_that_lands_then_errs_never_cross_links() {
    let base = cut_base();
    let body = big_project_bytes("AVRIL 14", 1);
    let blocks = put_writes(&base, &body);
    for (k, &block) in blocks.iter().enumerate() {
        let what = format!("write {k} of {} (block {block})", blocks.len());
        let disk = Rc::new(copy(&base));
        let mut s: Probed<RamDisk> = probed(&disk);
        log(&s).land_then_fail.set(Some(k));
        let (said, _) = ask_on(&mut s, &put_line(PATH, &body), &lines(&body), 0);
        assert!(said.starts_with("READY\n"), "{what}: {said}");
        let r = fat_check(&disk);
        assert!(
            r.cross_linked.is_empty() && r.short.is_empty(),
            "{what}: {r:?}"
        );
        // After a power cycle: the allocator starts from the FAT's front.
        let mut s: Probed<RamDisk> = probed(&disk);
        let vol = s.mount().unwrap();
        let next = FileName::new(Dir::Chimera, b"NEXT", b"BIN").unwrap();
        s.write(vol, next, &mut |w| w.put(&[7; 30_000])).unwrap();
        let again = big_project_bytes("AGAIN", 1);
        assert_eq!(
            ask(&mut s, &put_line(PATH, &again), &lines(&again)),
            "READY\nOK\n",
            "{what}"
        );
        let r = fat_check(&disk);
        assert!(
            r.cross_linked.is_empty() && r.short.is_empty(),
            "{what}: {r:?}"
        );
        assert_eq!(read(&mut s, vol, next).unwrap(), [7; 30_000], "{what}");
        let got = loads(&mut s).map(|(n, _)| n);
        assert_eq!(got.as_deref(), Some("AGAIN"), "{what}");
    }
}

/// Power cut after each block a put writes: nothing cross-linked or over
/// its chain, and the old pair loads, or the new file whole. A cut mid-
/// write can leave the new side's clusters lost (ADR 0048: no entry holds
/// them yet); they are counted, never the kept side's.
#[test]
fn a_power_cut_at_any_write_keeps_a_generation() {
    let base = cut_base();
    let body = big_project_bytes("AVRIL 14", 1);
    let blocks = put_writes(&base, &body);
    let mut most_lost = 0;
    for k in 0..blocks.len() {
        let what = format!("cut after write {k} of {}", blocks.len());
        let slot = Rc::new(CutDisk::new(copy(&base), Cut::After(k as u32)));
        let mut s: Probed<CutDisk> = probed(&slot);
        let (said, _) = ask_on(&mut s, &put_line(PATH, &body), &lines(&body), 0);
        assert!(said.starts_with("READY\n"), "{what}: {said}");
        slot.cut.set(Cut::Never);
        let r = fat_check(&slot.inner);
        assert!(
            r.cross_linked.is_empty() && r.short.is_empty(),
            "{what}: {r:?}"
        );
        most_lost = most_lost.max(r.lost.len());
        let got = loads(&mut probed(&slot));
        assert!(
            got == Some(("OLD".into(), Generation::new(6)))
                || got == Some(("AVRIL 14".into(), Generation::new(7))),
            "{what}: {got:?}"
        );
        swept_clean(&what, &slot, &slot.inner);
        assert_eq!(loads(&mut probed(&slot)), got, "{what}: swept");
    }
    let new_clusters = body.len().div_ceil(512);
    assert!(most_lost <= new_clusters, "{most_lost} lost");
    println!("power cut: at most {most_lost} clusters lost of {new_clusters}");
}

#[test]
fn a_device_error_mid_write_frees_the_chain() {
    // The FAT layer alone: a write that dies mid-stream on a data block.
    let disk = Rc::new(fat16(16_384, 1));
    let mut s: Probed<RamDisk> = probed(&disk);
    let vol = card(&mut s);
    let f = FileName::new(Dir::Chimera, b"DATA", b"BIN").unwrap();
    s.write(vol, f, &mut |w| w.put(&[1; 3_000])).unwrap();
    let blocks: Vec<u32> = {
        let probe = Rc::new(copy(&disk));
        let mut t: Probed<RamDisk> = probed(&probe);
        t.write(vol, f, &mut |w| w.put(&[2; 20_000])).unwrap();
        log(&t).writes.borrow().iter().map(|&(b, _)| b).collect()
    };
    for &block in &blocks {
        let d = Rc::new(copy(&disk));
        let mut t: Probed<RamDisk> = probed(&d);
        log(&t).fail_write.set(Some(block));
        assert!(t.write(vol, f, &mut |w| w.put(&[2; 20_000])).is_err());
        log(&t).fail_write.set(None);
        // What a failed flush leaves for later is freed by the next change.
        let other = FileName::new(Dir::Chimera, b"NEXT", b"BIN").unwrap();
        t.write(vol, other, &mut |w| w.put(b"x")).unwrap();
        let r = fat_check(&d);
        assert!(r.lost.is_empty(), "block {block}: lost {:?}", r.lost);
        assert!(
            r.cross_linked.is_empty() && r.short.is_empty(),
            "block {block}"
        );
    }
}

/// dosfstools' `fsck.fat -n` on what puts leave: a good one, then a device
/// error at every block one writes, each followed by the next change.
#[test]
#[ignore = "needs dosfstools: just test-fat-tools"]
fn fsck_passes_after_puts_and_device_errors() {
    use chimera_fat::volume::FsKind;
    let mut s = FatStore::new(tools::mkfs(FsKind::Fat16, 30_000, 1, 0x1600_0099));
    old_pair(&mut s);
    let base = copy(s.device());
    let body = big_project_bytes("AVRIL 14", 1);
    let f = tools::fsck(&base);
    assert_eq!(f.code, 0, "the old pair: {}", f.out);
    let blocks = put_writes(&base, &body);
    for (k, &block) in blocks.iter().enumerate().step_by(7) {
        let disk = Rc::new(copy(&base));
        let mut s: Probed<RamDisk> = probed(&disk);
        log(&s).fail_write.set(Some(block));
        let (said, _) = ask_on(&mut s, &put_line(PATH, &body), &lines(&body), 0);
        assert!(said.starts_with("READY\nERR put: "), "write {k}: {said}");
        log(&s).fail_write.set(None);
        let vol = s.mount().unwrap();
        let next = FileName::new(Dir::Chimera, b"NEXT", b"BIN").unwrap();
        s.write(vol, next, &mut |w| w.put(b"x")).unwrap();
        let f = tools::fsck(&disk);
        assert_eq!(f.code, 0, "write {k} (block {block}): {}", f.out);
    }
    let disk = Rc::new(copy(&base));
    let mut s: Probed<RamDisk> = probed(&disk);
    assert_eq!(
        ask(&mut s, &put_line(PATH, &body), &lines(&body)),
        "READY\nOK\n"
    );
    let f = tools::fsck(&disk);
    assert_eq!(f.code, 0, "after a good put: {}", f.out);
}

/// The FAT layer alone, a write whose block lands then errs at each block
/// it writes: whatever the entry ends up holding, the next write never
/// shares a cluster with it.
#[test]
fn a_write_that_lands_then_errs_leaves_no_shared_cluster() {
    let disk = Rc::new(fat16(16_384, 1));
    let mut s: Probed<RamDisk> = probed(&disk);
    let vol = card(&mut s);
    let f = FileName::new(Dir::Chimera, b"DATA", b"BIN").unwrap();
    s.write(vol, f, &mut |w| w.put(&[1; 3_000])).unwrap();
    let blocks: Vec<u32> = {
        let probe = Rc::new(copy(&disk));
        let mut t: Probed<RamDisk> = probed(&probe);
        t.write(vol, f, &mut |w| w.put(&[2; 20_000])).unwrap();
        log(&t).writes.borrow().iter().map(|&(b, _)| b).collect()
    };
    for (k, &block) in blocks.iter().enumerate() {
        let d = Rc::new(copy(&disk));
        let mut t: Probed<RamDisk> = probed(&d);
        log(&t).land_then_fail.set(Some(k));
        let _ = t.write(vol, f, &mut |w| w.put(&[2; 20_000]));
        // After a power cycle: the allocator starts from the FAT's front.
        let mut t: Probed<RamDisk> = probed(&d);
        let other = FileName::new(Dir::Chimera, b"NEXT", b"BIN").unwrap();
        t.write(vol, other, &mut |w| w.put(&[3; 20_000])).unwrap();
        let r = fat_check(&d);
        assert!(
            r.cross_linked.is_empty(),
            "block {block}: {:?}",
            r.cross_linked
        );
        assert!(r.short.is_empty(), "block {block}: {:?}", r.short);
    }
}
