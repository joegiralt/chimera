// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// The project saves the cut tests start from.

/// The 128-slot project the saves start from: `full()`, or 175 KB of
/// dense Sounds whose chain crosses FAT sectors.
type Start = fn() -> Box<Project>;

fn sparse() -> Box<Project> {
    full().0
}

fn dense() -> Box<Project> {
    full_dense_slots(128).0
}

fn project_gen(base: Start, n: u32) -> Box<Project> {
    let mut p = base();
    p.edit_part(PartId::ALL[0])
        .mix
        .set(PartParams::LEVEL, 0.1 * n as f32);
    p
}

fn save_gen<S: Store>(base: Start, s: &mut S, n: u32) -> ProjectNote {
    save_at(&mut Card::new(), s, &mut project_gen(base, n), 1)
}

/// A card holding saves 1 and 2.
fn two_saves(base: Start) -> RamDisk {
    let mut s = FatStore::new(with_clusters(CLUSTERS, 0xC0DE));
    for n in 1..=2 {
        let note = save_gen(base, &mut s, n);
        assert!(matches!(note, ProjectNote::Saved(_)), "save {n}: {note:?}");
    }
    copy(s.device())
}

/// `f` on the card save 3 left when cut at each of its writes, the cut
/// lifted, as at the next boot.
fn each_cut(base: Start, mut f: impl FnMut(&str, &Rc<CutDisk>)) {
    let before = two_saves(base);
    let writes = {
        let dry = slot(copy(&before));
        let mut s = probed(&dry);
        assert!(matches!(save_gen(base, &mut s, 3), ProjectNote::Saved(_)));
        log(&s).writes.borrow().len()
    };
    // 59 since the fixed matrix columns made the Sounds smaller.
    assert!(writes > 50, "{writes} writes");
    for k in 0..writes {
        let what = format!("cut at write {k} of {writes}");
        let cut = slot(copy(&before));
        cut.cut.set(Cut::After(k as u32));
        let note = op(&mut probed(&cut), |s, _| {
            Ok::<_, StoreError>(save_gen(base, s, 3))
        })
        .unwrap();
        assert!(!matches!(note, ProjectNote::Saved(_)), "{what}");
        cut.cut.set(Cut::Never);
        f(&what, &cut);
    }
}

/// `fat_check`'s lost clusters that FAT 2 holds too: what a sweep frees
/// on a card whose every directory `fat_check` walks.
fn lost_in_both(disk: &RamDisk) -> Vec<u32> {
    let l = layout_of(disk);
    fat_check(disk)
        .lost
        .into_iter()
        .filter(|&c| holds(&l, fat_value(disk, &l, 1, c)))
        .collect()
}

/// Each entry's chain and every data block as `before` had them.
fn entries_kept(what: &str, before: &RamDisk, after: &RamDisk) {
    let (b, a) = (fat_check(before), fat_check(after));
    assert_eq!(a.entries, b.entries, "{what}: entries");
    let l = layout_of(before);
    for e in &b.entries {
        for &c in &e.chain {
            let first = PART_LBA + l.cluster_block(c).unwrap();
            for blk in first..first + l.blocks_per_cluster() {
                assert_eq!(after.block(blk), before.block(blk), "{what}: block {blk}");
            }
        }
    }
}

#[test]
fn sweep_frees_every_cut_leak() {
    for base in [sparse as Start, dense] {
        cut_leaks_freed(base);
    }
}

fn cut_leaks_freed(base: Start) {
    let (mut leaks, mut most) = (0, 0);
    each_cut(base, |what, cut| {
        let before = copy(&cut.inner);
        let both = lost_in_both(&before);
        let lost = fat_check(&before).lost.len();
        (leaks, most) = (leaks + usize::from(lost > 0), most.max(lost));
        let first = swept(cut);
        assert_eq!(first.lost as usize, both.len(), "{what}: lost");
        assert_eq!(first.freed, first.lost, "{what}: freed");
        swept_clean(what, cut, &cut.inner);
        entries_kept(what, &before, &cut.inner);
    });
    // The cuts between the FAT's flush and the entry's write leak the
    // whole new chain.
    println!("{leaks} cuts leaked, the most {most} clusters");
    assert!(
        leaks >= 2 && most >= 40,
        "{leaks} cuts leaked, the most {most}"
    );
}

/// A delete of a file crossing a FAT sector, its FAT 2 write in the first
/// sector landing then erring: the store keeps that sector stale and the
/// rest of the chain as an orphan, both for the next change to heal.
fn arm_stale_and_orphan(what: &str, s: &mut probe::Probed<CutDisk>, vol: VolumeId) {
    let arm = FileName::new(Dir::Chimera, b"ARM", b"BIN").unwrap();
    s.write(vol, arm, &mut |w| w.put(&[0xA5; 300 * 512]))
        .unwrap_or_else(|e| panic!("{what}: the arming file, {e:?}"));
    let n = log(s).writes.borrow().len();
    // The delete writes the entry's block, then FAT 1's and FAT 2's first
    // sector: the third write lands and errs.
    log(s).land_then_fail.set(Some(n + 2));
    assert!(s.delete(vol, arm).is_err(), "{what}: the arming delete");
    log(s).land_then_fail.set(None);
}

#[test]
fn dry_run_writes_nothing() {
    each_cut(sparse, |what, cut| {
        let mut s = probed(cut);
        let vol = s.mount().unwrap();
        let held_before = fat_check(&cut.inner).lost.len();
        arm_stale_and_orphan(what, &mut s, vol);
        let armed = copy(&cut.inner);
        assert!(
            fat_check(&armed).lost.len() >= held_before + 40,
            "{what}: the orphan holds the chain's rest"
        );
        let writes = log(&s).writes.borrow().len();
        let got = s
            .sweep(vol, Sweep::DryRun, OWED, &mut marks_for(&**cut))
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_eq!(got.lost as usize, lost_in_both(&armed).len(), "{what}");
        assert_eq!(got.freed, 0, "{what}");
        assert_eq!(log(&s).writes.borrow().len(), writes, "{what}: a write");
        assert_eq!(blocks(&cut.inner), blocks(&armed), "{what}: the image");
    });
}

#[test]
fn sweep_is_idempotent() {
    each_cut(sparse, |what, cut| {
        sweep_until_clean(what, cut);
        let mut s = probed(cut);
        let vol = s.mount().unwrap();
        let again = s
            .sweep(vol, Sweep::Free, OWED, &mut marks_for(&**cut))
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_eq!(
            (again.lost, again.freed, again.healed),
            (0, 0, false),
            "{what}"
        );
        assert!(log(&s).writes.borrow().is_empty(), "{what}: a write");
    });
}
