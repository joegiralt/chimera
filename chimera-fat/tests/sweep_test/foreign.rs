// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn sweep_keeps_foreign_trees() {
    for (seed, disk) in [with_clusters(CLUSTERS, 0x1616), fat32(0x3232)]
        .into_iter()
        .enumerate()
    {
        let mut rng = XorShift(0x5EED + seed as u64);
        let (disk, lost) = foreign_card(disk, &[1, 5, 30], &mut rng);
        let l = layout_of(&disk);
        let before = copy(&disk);
        let got = swept(&disk);
        assert_eq!((got.lost, got.freed), (36, 36), "{:?}", l.kind());
        assert!(!got.healed);
        for c in 2..2 + l.clusters() {
            let want = match lost.contains(&c) {
                true => 0,
                false => fat_value(&before, &l, 0, c),
            };
            for copy in 0..2 {
                assert_eq!(
                    fat_value(&disk, &l, copy, c),
                    want,
                    "cluster {c} in FAT {copy}"
                );
            }
        }
        assert_eq!(outside_fats(&disk), outside_fats(&before), "a data block");
        assert_eq!(swept(&disk).freed, 0, "a second sweep");
    }
}

/// A FAT32 first-level `..` may name the root cluster.
#[test]
fn a_first_level_dot_dot_may_name_the_root_cluster() {
    let disk = fat32(0x3233);
    let mut t = Tree::new(&disk);
    let mut root = t.root();
    let d = t.mkdir(&mut root, *b"UP2ROOT    ", None);
    let first = layout_of(&disk).cluster_block(d.start).unwrap();
    disk.0.borrow_mut()[(PART_LBA + first) as usize][32 + 26] = 2;
    let disk = Rc::new(disk);
    assert_eq!(swept(&disk).freed, 0);
}
