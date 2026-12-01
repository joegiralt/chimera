// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

#[path = "../common/image.rs"]
mod image;
#[path = "../common/probe.rs"]
mod probe;

use chimera_fat::FatStore;
use chimera_fat::dir::{ShortName, Slot, lfn_checksum, parse};
use chimera_fat::volume::{FsKind, Layout, Link, Root, first_partition, layout};
use chimera_hal::store::{Dir, FileName, Store, StoreError, Unsupported, VolumeId};
use chimera_hal::units::{BlockCount, Bytes, FileBlock};
use core::cell::RefCell;
use embedded_sdmmc::BlockDevice;
use image::{
    Cut, CutDisk, DiskError, Overlay, PART_LBA, RamDisk, exfat, exfat_superfloppy, fat16, fat32,
    layout_of, pattern, superfloppy, with_clusters,
};
use probe::{Probed, Sink, XorShift, consistent, fats, fats_equal, free, log, probed, suite};
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

mod alloc;
mod dirs;
mod errors;
mod files;
mod fuzzed;
mod mount;
mod runs;

// Images for the file-level tests.

/// FAT16's fewest clusters: its FAT's last sector is partial, with zeros
/// past the last cluster.
const CLUSTERS: u32 = 4_085;

fn copy(disk: &RamDisk) -> RamDisk {
    RamDisk(RefCell::new(disk.0.borrow().clone()))
}

fn name(stem: &[u8]) -> FileName {
    FileName::new(Dir::Chimera, stem, b"BIN").unwrap()
}

/// A small FAT16 card with `/CHIMERA` made, and its id.
fn card() -> (Rc<RamDisk>, VolumeId) {
    let disk = Rc::new(with_clusters(CLUSTERS, 7));
    let mut s = probed(&disk);
    let vol = s.mount().unwrap();
    s.make_dir(vol, Dir::Chimera).unwrap();
    (disk, vol)
}

/// FAT32 with a valid FSInfo holding a real free count.
fn fat32_counted(serial: u32) -> RamDisk {
    let d = fat32(serial);
    let l = layout_of(&d);
    let at = (PART_LBA + l.fs_info().unwrap()) as usize;
    d.0.borrow_mut()[at][488..492].copy_from_slice(&(l.clusters() - 1).to_le_bytes());
    d
}

/// Sets cluster `c`'s entry in every FAT.
fn put(disk: &RamDisk, c: u32, v: u32) {
    let l = layout_of(disk);
    let mut blocks = disk.0.borrow_mut();
    for at in l.fat_copies(l.fat_block(c)) {
        l.put_entry(&mut blocks[(PART_LBA + at) as usize], c, v);
    }
}

/// Marks every free cluster but the first `keep` bad, in every FAT.
fn fill(disk: &RamDisk, keep: u32) {
    let l = layout_of(disk);
    let mut kept = 0;
    for c in 2..l.clusters() + 2 {
        if l.entry(&disk.block(PART_LBA + l.fat_block(c)), c) != 0 {
            continue;
        }
        if kept < keep {
            kept += 1;
            continue;
        }
        put(disk, c, l.end_mark() - 8);
    }
    assert_eq!(kept, keep);
}

/// The block and offset of the file or directory entry named `name83`
/// (space padded, no dot); labels are skipped.
fn entry(disk: &RamDisk, name83: &[u8; 11]) -> (u32, usize) {
    let blocks = disk.0.borrow();
    (PART_LBA as usize..blocks.len())
        .flat_map(|b| (0..512).step_by(32).map(move |at| (b, at)))
        .find(|&(b, at)| &blocks[b][at..at + 11] == name83 && blocks[b][at + 11] & 0x08 == 0)
        .map(|(b, at)| (b as u32, at))
        .expect("entry on the image")
}

/// `name83`'s start cluster.
fn start(disk: &RamDisk, name83: &[u8; 11]) -> u32 {
    let (b, at) = entry(disk, name83);
    let e = disk.block(b);
    u32::from(u16::from_le_bytes([e[at + 26], e[at + 27]]))
        | u32::from(u16::from_le_bytes([e[at + 20], e[at + 21]])) << 16
}

/// Absolute block `block`'s slot at byte `at` becomes `raw`.
fn poke(disk: &RamDisk, block: u32, at: usize, raw: &[u8; 32]) {
    disk.0.borrow_mut()[block as usize][at..at + 32].copy_from_slice(raw);
}

/// A raw entry: an 11-byte name and an attribute.
fn raw(name: &[u8; 11], attr: u8) -> [u8; 32] {
    let mut r = [0; 32];
    r[..11].copy_from_slice(name);
    r[11] = attr;
    r
}

/// The root's first block, absolute.
fn root_block(disk: &RamDisk) -> u32 {
    let l = layout_of(disk);
    PART_LBA
        + match l.root() {
            Root::Fixed { first, .. } => first,
            Root::Cluster(c) => l.cluster_block(c).unwrap(),
        }
}

/// Every block of both FATs.
fn fat_region(disk: &RamDisk) -> Vec<[u8; 512]> {
    let l = layout_of(disk);
    let (fat1, fat2) = fats(&l);
    let at = |b: u32| (PART_LBA + b) as usize;
    disk.0.borrow()[at(fat1)..at(2 * fat2 - fat1)].to_vec()
}

fn read_back<D: BlockDevice<Error = DiskError>>(
    s: &mut Probed<D>,
    vol: VolumeId,
    f: FileName,
) -> Vec<u8> {
    let mut sink = Sink::default();
    s.read(vol, f, &mut sink).unwrap();
    sink.0
}
