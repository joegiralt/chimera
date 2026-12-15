// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The lost-cluster sweep (private #360): a 128-slot project save cut at every
//! write leaves nothing a sweep can't free; a dry run writes nothing; a
//! computer's tree beside `/CHIMERA` keeps every byte; every doubt stops
//! the sweep before its first write; and a sweep stopped by a fault or a
//! cut leaves nothing crossed or short.

#[path = "../common/ab.rs"]
mod ab;
#[path = "../common/image.rs"]
mod image;
#[path = "../common/probe.rs"]
mod probe;
#[path = "../common/tree.rs"]
mod tree;

use ab::{copy, op, slot};
use chimera_core::block::Block as _;
use chimera_core::part::PartParams;
use chimera_core::project::test_support::{full, full_dense_slots, save_at};
use chimera_core::project::{PartId, Project, ProjectNote};
use chimera_core::storage::Card;
use chimera_fat::FatStore;
use chimera_fat::sweep::{MAX_DEPTH, max_lost};
use chimera_fat::volume::{FsKind, Layout, Root};
use chimera_hal::store::{
    Dir, Doubt, FileName, MAX_CHAIN_BYTES, Store, StoreError, Sweep, SweepSeen, Swept, VolumeId,
};
use core::cell::Cell;
use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx};
use image::{
    Cut, CutDisk, DiskError, PART_LBA, RamDisk, fat_check, fat32, layout_of, with_clusters,
};
use probe::{OWED, XorShift, log, marks_for, probed, sweep_on, swept, swept_clean};
use std::rc::Rc;
use tree::{DOT, Tree, lfn_run, raw, short_name};

mod doubts;
mod faults;
mod foreign;
mod leaks;
mod stale;

/// FAT16, 512 B clusters: a 128-slot project spans many.
const CLUSTERS: u32 = 4_200;

// What the card holds.

/// `c`'s value in FAT `copy` (0: FAT 1).
fn fat_value(disk: &RamDisk, l: &Layout, copy: usize, c: u32) -> u32 {
    let at = l.fat_copies(l.fat_block(c)).nth(copy).unwrap();
    l.entry(&disk.block(PART_LBA + at), c)
}

/// A value that holds a cluster: a link or an end mark.
fn holds(l: &Layout, v: u32) -> bool {
    v != 0 && (l.holds(v) || v >= l.end_mark() - 7)
}

fn blocks(disk: &RamDisk) -> Vec<[u8; 512]> {
    disk.0.borrow().clone()
}

/// Every block outside the FATs and FSInfo.
fn outside_fats(disk: &RamDisk) -> Vec<[u8; 512]> {
    let l = layout_of(disk);
    let fats = l.fat1().start..l.fat1().start + 2 * l.fat1().len() as u32;
    disk.0
        .borrow()
        .iter()
        .enumerate()
        .filter(|&(i, _)| {
            let lba = (i as u32).wrapping_sub(PART_LBA);
            !(fats.contains(&lba) || l.fs_info() == Some(lba))
        })
        .map(|(_, b)| *b)
        .collect()
}

/// `swept_clean`'s boots, for a card `fat_check` can't judge (a tree
/// beside `/CHIMERA`). Returns what they freed.
fn sweep_until_clean<D: BlockDevice<Error = DiskError>>(what: &str, disk: &Rc<D>) -> u32 {
    let mut freed = 0;
    for _ in 0..3 {
        let s = swept(disk);
        freed += s.freed;
        if s.freed == 0 && !s.healed {
            return freed;
        }
    }
    panic!("{what}: three sweeps and still finding");
}

// A computer's tree beside `/CHIMERA`.

const ATTR_HIDDEN_FILE: u8 = 0x22;

/// `/CHIMERA` through the store, then a computer's files around it, then
/// `lost` chains: the clusters they hold.
fn foreign_card(disk: RamDisk, lost: &[u32], rng: &mut XorShift) -> (Rc<RamDisk>, Vec<u32>) {
    let disk = Rc::new(disk);
    {
        let mut s = probed(&disk);
        let vol = s.mount().unwrap();
        for (i, d) in [Dir::Chimera, Dir::Projects, Dir::Sounds]
            .into_iter()
            .enumerate()
        {
            s.make_dir(vol, d).unwrap();
            let f = FileName::new(d, format!("K{i}").as_bytes(), b"BIN").unwrap();
            s.write(vol, f, &mut |w| w.put(&[i as u8; 3_000])).unwrap();
        }
    }
    let mut t = Tree::new(&disk);
    let mut root = t.root();
    let mut svi = t.mkdir(
        &mut root,
        *b"SYSTEM~1   ",
        Some("System Volume Information"),
    );
    t.file(
        &mut svi,
        *b"INDEXE~1   ",
        Some("IndexerVolumeGuid"),
        (76, 0),
        1,
        None,
    );
    let mut trashes = t.mkdir(&mut root, *b"TRASHE~1   ", Some(".Trashes"));
    t.file(
        &mut trashes,
        *b"_~1     TXT",
        Some("._song.txt"),
        (4_096, 0),
        2,
        Some(rng),
    );
    let mut music = t.mkdir(&mut root, *b"MY MUSIC   ", None);
    let mut deep = t.mkdir(
        &mut music,
        [
            0x05, b'L', b'E', b'V', b'1', b' ', b' ', b' ', b' ', b' ', b' ',
        ],
        None,
    );
    let mut deeper = t.mkdir(&mut deep, *b"$LEV2~1    ", Some("$lev2 with a long name"));
    for (i, name) in [
        *b"SONG~1  WAV",
        *b"_SONG_  WAV",
        *b"$TMP$   TMP",
        *b"A B     TXT",
        [
            0x05, b'X', b' ', b' ', b' ', b' ', b' ', b' ', b'T', b'X', b'T',
        ],
        [
            0x82, 0xA0, 0x81, b'Z', b' ', b' ', b' ', b' ', b' ', b' ', b' ',
        ],
        *b"BANK_1  BNK",
    ]
    .into_iter()
    .enumerate()
    {
        let dir = match i % 4 {
            0 => &mut root,
            1 => &mut music,
            2 => &mut deep,
            _ => &mut deeper,
        };
        let long = (i % 2 == 0).then(|| format!("A long name number {i}.wav"));
        t.file(
            dir,
            name,
            long.as_deref(),
            (700 * (i as u32 + 1), 0),
            i as u8,
            Some(rng),
        );
    }
    let mut dotfile = raw(*b"_~2     TXT", ATTR_HIDDEN_FILE, 0, 0);
    let c = t.take(1, None);
    t.fill(&c, Some(9));
    dotfile[26..28].copy_from_slice(&(c[0] as u16).to_le_bytes());
    dotfile[20..22].copy_from_slice(&((c[0] >> 16) as u16).to_le_bytes());
    dotfile[28..32].copy_from_slice(&4u32.to_le_bytes());
    t.put_named(&mut root, dotfile, Some("._DS_Store"));
    // A deleted entry whose stale start is a live file's cluster.
    let mut gone = raw(*b"XGONE   TXT", 0x20, c[0], 4);
    gone[0] = 0xE5;
    t.put(&mut root, gone);
    let lost: Vec<u32> = lost.iter().flat_map(|&n| t.lose(n, Some(rng))).collect();
    (disk, lost)
}

// Every doubt, before the first write.

/// A small tree on `disk`: a file, a directory two deep holding two more,
/// and one lost chain. Returns the tree's handles.
struct Base {
    disk: RamDisk,
    file: Vec<u32>,
    sub: tree::DirAt,
    subsub: tree::DirAt,
    other: Vec<u32>,
}

fn base(kind: FsKind) -> Base {
    let disk = match kind {
        FsKind::Fat16 => with_clusters(CLUSTERS, 0xD0B7),
        FsKind::Fat32 => fat32(0xD0B7),
    };
    let mut t = Tree::new(&disk);
    let mut root = t.root();
    let file = t
        .file(&mut root, *b"FILE    BIN", None, (3 * 512, 0), 1, None)
        .chain;
    let mut sub = t.mkdir(&mut root, *b"SUB        ", Some("sub"));
    let other = t
        .file(&mut sub, *b"OTHER   BIN", None, (2 * 512, 0), 2, None)
        .chain;
    let subsub = t.mkdir(&mut sub, *b"SUBSUB     ", None);
    t.lose(3, None);
    let (sub, subsub) = (sub.clone(), subsub.clone());
    Base {
        disk,
        file,
        sub,
        subsub,
        other,
    }
}

fn set_fat(disk: &RamDisk, l: &Layout, c: u32, v: u32) {
    for copy in l.fat_copies(l.fat_block(c)) {
        let mut d = disk.0.borrow_mut();
        l.put_entry(&mut d[(PART_LBA + copy) as usize], c, v);
    }
}

/// The sweep on `disk` in `Free`: the doubt, nothing written, the image as
/// it was.
fn refused(what: &str, disk: RamDisk, want: Doubt) {
    let before = blocks(&disk);
    let disk = Rc::new(disk);
    let mut s = probed(&disk);
    let vol = s.mount().unwrap();
    let got = s.sweep(vol, Sweep::Free, OWED, &mut marks_for(&*disk));
    assert_eq!(got.map_err(|(d, _)| d), Err(want), "{what}");
    assert!(log(&s).writes.borrow().is_empty(), "{what}: a write");
    assert_eq!(blocks(&disk), before, "{what}: the image");
}

/// A block device whose reads fail from the `after`th on.
struct FailAfter {
    inner: RamDisk,
    after: Cell<u32>,
    reads: Cell<u32>,
}

impl BlockDevice for FailAfter {
    type Error = DiskError;

    fn read(&self, blocks: &mut [Block], start: BlockIdx) -> Result<(), DiskError> {
        let n = self.reads.get();
        self.reads.set(n + 1);
        if n >= self.after.get() {
            return Err(DiskError);
        }
        self.inner.read(blocks, start)
    }

    fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), DiskError> {
        self.inner.write(blocks, start)
    }

    fn num_blocks(&self) -> Result<BlockCount, DiskError> {
        self.inner.num_blocks()
    }
}
