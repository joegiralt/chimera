// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A card with lost clusters, a FAT 2 sector behind, and FSInfo: every
/// kind of write the free phase makes. Returns the lost clusters.
fn leaky(kind: FsKind) -> (RamDisk, Vec<u32>) {
    let disk = match kind {
        FsKind::Fat16 => with_clusters(CLUSTERS, 0x1EA4),
        FsKind::Fat32 => fat32(0x1EA4),
    };
    let mut rng = XorShift(0xBEEF);
    let (disk, lost) = foreign_card(disk, &[2, 300, 40], &mut rng);
    let l = layout_of(&disk);
    let last = (2..2 + l.clusters())
        .rev()
        .find(|&c| holds(&l, fat_value(&disk, &l, 0, c)))
        .unwrap();
    let fat2 = l.fat_copies(l.fat_block(last)).nth(1).unwrap();
    let mut d = disk.0.borrow_mut();
    l.put_entry(&mut d[(PART_LBA + fat2) as usize], last, 0);
    drop(d);
    (Rc::try_unwrap(disk).ok().unwrap(), lost)
}

#[test]
fn sweep_read_error_frees_nothing() {
    for kind in [FsKind::Fat16, FsKind::Fat32] {
        let (base, _) = leaky(kind);
        let total = {
            let d = Rc::new(FailAfter {
                inner: copy(&base),
                after: Cell::new(u32::MAX),
                reads: Cell::new(0),
            });
            let mut s = probed(&d);
            let vol = s.mount().unwrap();
            d.reads.set(0);
            s.sweep(vol, Sweep::Free, OWED, &mut marks_for(&*d))
                .unwrap();
            assert!(!log(&s).writes.borrow().is_empty());
            // The free phase's reads come after its first write: only
            // the read phases' count.
            d.reads.get()
        };
        for after in (0..total).step_by(7).chain([total - 1]) {
            let d = Rc::new(FailAfter {
                inner: copy(&base),
                after: Cell::new(u32::MAX),
                reads: Cell::new(0),
            });
            let mut s = probed(&d);
            let vol = s.mount().unwrap();
            d.reads.set(0);
            d.after.set(after);
            let got = s.sweep(vol, Sweep::Free, OWED, &mut marks_for(&*d));
            if let Err((Doubt::Unreadable, _)) = got {
                assert!(log(&s).writes.borrow().is_empty(), "{kind:?} read {after}");
                assert_eq!(blocks(&d.inner), blocks(&base), "{kind:?} read {after}");
            } else {
                // Past the read phases: the failure fell in the free phase.
                assert!(
                    matches!(got, Err((Doubt::Card(_), _))),
                    "{kind:?} read {after}: {got:?}"
                );
            }
        }
        for armed in ["fail_reads", "absent"] {
            let disk = Rc::new(copy(&base));
            let mut s = probed(&disk);
            let vol = s.mount().unwrap();
            match armed {
                "fail_reads" => log(&s).fail_reads.set(u32::MAX),
                _ => log(&s).absent.set(true),
            }
            let got = s.sweep(vol, Sweep::Free, OWED, &mut marks_for(&*disk));
            assert!(
                matches!(
                    got,
                    Err((Doubt::Unreadable | Doubt::Card(StoreError::NoCard), _))
                ),
                "{kind:?} {armed}: {got:?}"
            );
            assert!(log(&s).writes.borrow().is_empty());
            assert_eq!(blocks(&disk), blocks(&base));
        }
    }
}

/// FAT 1 as `before` had it, but `lost` clusters each as they were or
/// free, and only free once `done`; with `done`, FAT 2 the same.
fn fat_kept(what: &str, image: &RamDisk, before: &RamDisk, lost: &[u32], done: bool) {
    let l = layout_of(before);
    for c in 2..2 + l.clusters() {
        let (was, now) = (fat_value(before, &l, 0, c), fat_value(image, &l, 0, c));
        let ok = match (lost.contains(&c), done) {
            (false, _) => now == was,
            (true, false) => now == was || now == 0,
            (true, true) => now == 0,
        };
        assert!(ok, "{what}: cluster {c} was {was:#x}, now {now:#x}");
        if done {
            assert_eq!(
                fat_value(image, &l, 1, c),
                now,
                "{what}: cluster {c} in FAT 2"
            );
        }
    }
}

/// What a free phase stopped partway may leave: FAT 1 changed only where
/// it freed a lost cluster, no data block touched; then the next boots'
/// sweeps free the rest.
fn after_a_stopped_sweep<D: BlockDevice<Error = DiskError>>(
    what: &str,
    disk: &Rc<D>,
    image: &RamDisk,
    (before, lost): (&RamDisk, &[u32]),
    got: SweepSeen,
) {
    assert!(matches!(got, Err((Doubt::Card(_), _))), "{what}: {got:?}");
    fat_kept(what, image, before, lost, false);
    assert_eq!(
        outside_fats(image),
        outside_fats(before),
        "{what}: a data block"
    );
    sweep_until_clean(what, disk);
    fat_kept(what, image, before, lost, true);
    let r = fat_check(image);
    assert!(
        r.cross_linked.is_empty() && r.short.is_empty(),
        "{what}: {r:?}"
    );
}

/// The free phase's writes, in order.
fn free_writes(base: &RamDisk) -> Vec<u32> {
    let disk = Rc::new(copy(base));
    let mut s = probed(&disk);
    let vol = s.mount().unwrap();
    let got: Swept = s
        .sweep(vol, Sweep::Free, OWED, &mut marks_for(&*disk))
        .unwrap();
    assert!(got.freed > 300 && got.healed);
    log(&s).writes.borrow().iter().map(|&(b, _)| b).collect()
}

#[test]
fn sweep_write_error_is_safe() {
    for kind in [FsKind::Fat16, FsKind::Fat32] {
        let (base, lost) = leaky(kind);
        let writes = free_writes(&base);
        for (k, &block) in writes.iter().enumerate() {
            for land in [false, true] {
                let what = format!(
                    "{kind:?} {} at write {k} (block {block})",
                    ["fail_write", "land_then_fail"][usize::from(land)]
                );
                let disk = Rc::new(copy(&base));
                let mut s = probed(&disk);
                let vol = s.mount().unwrap();
                match land {
                    false => log(&s).fail_write.set(Some(block)),
                    true => log(&s).land_then_fail.set(Some(k)),
                }
                let got = s.sweep(vol, Sweep::Free, OWED, &mut marks_for(&*disk));
                after_a_stopped_sweep(&what, &disk, &disk, (&base, &lost), got);
            }
        }
    }
}

#[test]
fn sweep_cut_is_safe() {
    for kind in [FsKind::Fat16, FsKind::Fat32] {
        let (base, lost) = leaky(kind);
        let writes = free_writes(&base);
        for k in 0..writes.len() {
            let what = format!("{kind:?} cut at write {k} of {}", writes.len());
            let cut = slot(copy(&base));
            cut.cut.set(Cut::After(k as u32));
            let got = sweep_on(&cut, Sweep::Free);
            cut.cut.set(Cut::Never);
            after_a_stopped_sweep(&what, &cut, &cut.inner, (&base, &lost), got);
        }
    }
}
