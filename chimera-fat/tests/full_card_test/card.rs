// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Cards laid out as the owner's is, holding a stock DX7 library of
//! the reporter's shape (chimera-releases#16). Only written blocks take RAM.

use super::image::{DiskError, PART_LBA, fat32_head};
use super::tree::{DOT, DOT_DOT, lfn_run, raw};
use chimera_fat::Medium;
use chimera_fat::volume::{Layout, Root, first_partition, layout};
use core::cell::RefCell;
use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx};
use std::collections::HashMap;
use std::rc::Rc;

/// The owner's 16 GB card: 485,936 clusters of 32 KB (ADR 0094).
pub const GB16: u32 = 485_936;
/// The same clusters on 8 GB.
pub const GB8: u32 = GB16 / 2;
/// A 32 GB one, the most FAT32 that a card is sold with.
pub const GB32: u32 = 2 * GB16;
pub const PER_CLUSTER: u8 = 64;

/// The reporter's library: directories, files and bytes a file (96 MB).
pub const DIRS: usize = 510;
pub const FILES: usize = 17_345;
pub const FILE_BYTES: u32 = 5_800;
/// Its deepest directory, the root being 0.
pub const DEPTH: usize = 9;

const ATTR_DIR: u8 = 0x10;
const ATTR_FILE: u8 = 0x20;
const END: u32 = 0x0FFF_FFFF;

/// A card's blocks; one never written reads zeros.
pub struct SparseDisk {
    blocks: RefCell<HashMap<u32, [u8; 512]>>,
    total: u32,
}

impl SparseDisk {
    pub fn block(&self, lba: u32) -> [u8; 512] {
        self.blocks.borrow().get(&lba).copied().unwrap_or([0; 512])
    }

    pub fn put(&self, lba: u32, block: [u8; 512]) {
        assert!(lba < self.total, "a write at {lba}, past the card's end");
        self.blocks.borrow_mut().insert(lba, block);
    }

    pub fn layout(&self) -> Layout {
        let part = first_partition(&self.block(0)).unwrap();
        layout(&self.block(part.lba), part).unwrap().0
    }

    /// Every block that isn't zeros.
    pub fn image(&self) -> HashMap<u32, [u8; 512]> {
        let mut all = self.blocks.borrow().clone();
        all.retain(|_, block| *block != [0; 512]);
        all
    }

    /// Clusters FAT 1 holds.
    pub fn held(&self) -> u32 {
        let volume = self.layout();
        (2..volume.clusters() + 2)
            .filter(|&cluster| {
                let block = self.block(PART_LBA + volume.fat_block(cluster));
                volume.entry(&block, cluster) != 0
            })
            .count() as u32
    }
}

/// The card with no bus or clock, for what a test writes and checks.
pub struct Plain(pub Rc<SparseDisk>);

impl BlockDevice for Plain {
    type Error = DiskError;

    fn read(&self, blocks: &mut [Block], start: BlockIdx) -> Result<(), DiskError> {
        for (at, block) in (start.0..).zip(blocks) {
            block.contents = self.0.block(at);
        }
        Ok(())
    }

    fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), DiskError> {
        for (at, block) in (start.0..).zip(blocks) {
            self.0.put(at, block.contents);
        }
        Ok(())
    }

    fn num_blocks(&self) -> Result<BlockCount, DiskError> {
        Ok(BlockCount(self.0.total))
    }
}

impl Medium for Plain {}

/// Where the walk meets the directory at `DEPTH`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deepest {
    First,
    Last,
}

/// Writes a tree depth first, as a computer's copy does.
struct Writer<'a> {
    disk: &'a SparseDisk,
    volume: Layout,
    next: u32,
}

impl Writer<'_> {
    /// The next cluster, its chain ended.
    fn take(&mut self) -> u32 {
        let cluster = self.next;
        self.next += 1;
        self.link(cluster, END);
        cluster
    }

    fn link(&self, cluster: u32, value: u32) {
        for copy in self.volume.fat_copies(self.volume.fat_block(cluster)) {
            let mut block = self.disk.block(PART_LBA + copy);
            let at = cluster as usize % 128 * 4;
            block[at..at + 4].copy_from_slice(&value.to_le_bytes());
            self.disk.put(PART_LBA + copy, block);
        }
    }

    /// `entries` in directory cluster `cluster`, from slot `from`.
    fn fill(&self, cluster: u32, from: usize, entries: &[[u8; 32]]) {
        assert!(
            from + entries.len() <= usize::from(PER_CLUSTER) * 16,
            "more entries than a directory cluster holds"
        );
        let first = PART_LBA + self.volume.cluster_block(cluster).unwrap();
        for (slot, entry) in (from..).zip(entries) {
            let lba = first + slot as u32 / 16;
            let mut block = self.disk.block(lba);
            block[slot % 16 * 32..][..32].copy_from_slice(entry);
            self.disk.put(lba, block);
        }
    }

    /// `files` one-cluster files, each behind its long name.
    fn files(&mut self, files: usize) -> Vec<[u8; 32]> {
        let mut entries = Vec::new();
        for number in 0..files {
            let mut short = *b"BANK0000SYX";
            short[4..8].copy_from_slice(format!("{number:04}").as_bytes());
            entries.extend(lfn_run(&short, &format!("bank{number:04}.syx")));
            entries.push(raw(short, ATTR_FILE, self.take(), FILE_BYTES));
        }
        entries
    }
}

fn dir_name(number: usize) -> [u8; 11] {
    let mut name = *b"DIR0000    ";
    name[3..7].copy_from_slice(format!("{number:04}").as_bytes());
    name
}

/// A directory of the library, by its place in the copy.
struct Node {
    parent: Option<usize>,
    name: [u8; 11],
}

/// `/PFM3/DX7`, a chain down to `DEPTH`, and the rest side by side in DX7.
fn shape(deepest: Deepest) -> Vec<Node> {
    let node = |parent, name| Node { parent, name };
    let mut dirs = vec![node(None, *b"PFM3       "), node(Some(0), *b"DX7        ")];
    let deep = DEPTH - 2;
    let wide = DIRS - 2 - deep;
    let side = |dirs: &mut Vec<Node>| {
        for _ in 0..wide {
            dirs.push(node(Some(1), dir_name(dirs.len())));
        }
    };
    let down = |dirs: &mut Vec<Node>| {
        for step in 0..deep {
            let parent = if step == 0 { 1 } else { dirs.len() - 1 };
            dirs.push(node(Some(parent), dir_name(dirs.len())));
        }
    };
    match deepest {
        Deepest::First => {
            down(&mut dirs);
            side(&mut dirs);
        }
        Deepest::Last => {
            side(&mut dirs);
            down(&mut dirs);
        }
    }
    dirs
}

/// A card holding `clusters` clusters and no file.
pub fn empty_card(clusters: u32) -> Rc<SparseDisk> {
    let (head, total) = fat32_head(clusters, PER_CLUSTER, 0x0D07);
    Rc::new(SparseDisk {
        blocks: RefCell::new((0..).zip(head).collect()),
        total,
    })
}

/// A card of `clusters` with the stock library in its root, before Chimera.
pub fn stock_card(clusters: u32, deepest: Deepest) -> Rc<SparseDisk> {
    let disk = empty_card(clusters);
    let volume = disk.layout();
    let Root::Cluster(root) = volume.root() else {
        panic!("a FAT32 card");
    };
    let mut writer = Writer {
        disk: &disk,
        volume,
        next: root + 1,
    };
    let dirs = shape(deepest);
    assert_eq!(dirs.len(), DIRS, "the report's directories");
    let starts: Vec<u32> = dirs.iter().map(|_| writer.take()).collect();
    // The root's slot 0 is its label.
    writer.fill(root, 1, &[raw(dirs[0].name, ATTR_DIR, starts[0], 0)]);
    for (number, dir) in dirs.iter().enumerate() {
        let parent = dir.parent.map_or(0, |parent| starts[parent]);
        let mut entries = vec![
            raw(DOT, ATTR_DIR, starts[number], 0),
            raw(DOT_DOT, ATTR_DIR, parent, 0),
        ];
        for (child, start) in dirs.iter().zip(&starts) {
            if child.parent == Some(number) {
                entries.push(raw(child.name, ATTR_DIR, *start, 0));
            }
        }
        entries.extend(writer.files(FILES / DIRS + usize::from(number < FILES % DIRS)));
        writer.fill(starts[number], 0, &entries);
    }
    disk
}

/// `count` clusters no entry reaches, as a cut leaves a chain: one after
/// the other, from the card's last half.
pub fn lose(disk: &SparseDisk, count: u32) {
    let writer = Writer {
        disk,
        volume: disk.layout(),
        next: 0,
    };
    let first = writer.volume.clusters() / 2;
    for cluster in first..first + count {
        let last = cluster + 1 == first + count;
        writer.link(cluster, if last { END } else { cluster + 1 });
    }
}
