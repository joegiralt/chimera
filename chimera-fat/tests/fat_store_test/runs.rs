// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The bytes `runs` names, read raw from the device, cut to `len`.
fn raw_runs(disk: &RamDisk, runs: &[(u32, u32)], len: u32) -> Vec<u8> {
    let mut out: Vec<u8> = runs
        .iter()
        .flat_map(|&(at, n)| (at..at + n).flat_map(|b| disk.block(b)))
        .collect();
    out.truncate(len as usize);
    out
}

#[test]
fn runs_name_the_files_blocks_on_the_device() {
    let (disk, vol) = card();
    let mut s = probed(&disk);
    let cluster = layout_of(&disk).cluster_bytes() as usize;
    let body = pattern(3, 3 * cluster + 100);
    s.write(vol, name(b"DATA"), &mut |w| w.put(&body)).unwrap();
    let mut runs = Vec::new();
    let (len, _) = s
        .runs(vol, name(b"DATA"), &mut |at, n| runs.push((at, n)))
        .unwrap();
    assert_eq!(len as usize, body.len());
    assert_eq!(runs.len(), 1, "a fresh file on an empty card is one run");
    assert_eq!(runs[0].1, (body.len() as u32).div_ceil(512));
    assert_eq!(raw_runs(&disk, &runs, len), body);
}

#[test]
fn runs_split_where_the_chain_jumps() {
    let (disk, vol) = card();
    let cluster = layout_of(&disk).cluster_bytes() as usize;
    let body = pattern(4, 3 * cluster);
    let mut s = probed(&disk);
    s.write(vol, name(b"DATA"), &mut |w| w.put(&body)).unwrap();
    let first = start(&disk, b"DATA    BIN");
    s.delete(vol, name(b"DATA")).unwrap();
    // A fresh store starts its search at cluster 2: it takes `first` again,
    // then has to jump the bad cluster after it.
    put(&disk, first + 1, layout_of(&disk).end_mark() - 8);
    let mut s = probed(&disk);
    s.write(vol, name(b"DATA"), &mut |w| w.put(&body)).unwrap();
    let mut runs = Vec::new();
    let (len, _) = s
        .runs(vol, name(b"DATA"), &mut |at, n| runs.push((at, n)))
        .unwrap();
    let per = (cluster / 512) as u32;
    assert_eq!(runs.len(), 2);
    assert_eq!((runs[0].1, runs[1].1), (per, 2 * per));
    assert_eq!(raw_runs(&disk, &runs, len), body);
}

#[test]
fn runs_follow_a_fragmented_chain() {
    let (disk, vol) = card();
    let mut s = probed(&disk);
    let cluster = layout_of(&disk).cluster_bytes() as usize;
    let a = pattern(1, 2 * cluster);
    let b = pattern(2, cluster);
    let c = pattern(3, 5 * cluster + 77);
    s.write(vol, name(b"A"), &mut |w| w.put(&a)).unwrap();
    s.write(vol, name(b"B"), &mut |w| w.put(&b)).unwrap();
    s.delete(vol, name(b"A")).unwrap();
    // A fresh store searches from cluster 2: it fills A's hole, then jumps B.
    let mut s = probed(&disk);
    s.write(vol, name(b"C"), &mut |w| w.put(&c)).unwrap();
    let r = Store::runs(&mut s, vol, name(b"C")).unwrap();
    assert_eq!(r.len.get() as usize, c.len());
    assert!(r.ext.runs() > 1, "C jumps over B");
    let max = BlockCount::new(u32::MAX).unwrap();
    let raw: Vec<u8> = r
        .ext
        .transfers(FileBlock::new(0), u32::MAX, max)
        .flat_map(|(at, n)| (at.get()..at.get() + n.get()).flat_map(|b| disk.block(b)))
        .take(c.len())
        .collect();
    assert_eq!(raw, c);
}

#[test]
fn runs_of_a_missing_file_is_not_found() {
    let (disk, vol) = card();
    let mut s = probed(&disk);
    let mut f = |_, _| panic!("no runs");
    assert_eq!(
        s.runs(vol, name(b"NONE"), &mut f),
        Err(StoreError::NotFound)
    );
}

/// The card `base` with its partition moved to `at` by the MBR: block `at`
/// onward is the partition's, read through to `base`'s.
struct High {
    base: Rc<RamDisk>,
    at: u32,
}

impl BlockDevice for High {
    type Error = image::DiskError;

    fn read(
        &self,
        blocks: &mut [embedded_sdmmc::Block],
        start: embedded_sdmmc::BlockIdx,
    ) -> Result<(), image::DiskError> {
        for (i, b) in blocks.iter_mut().enumerate() {
            let idx = start.0 + i as u32;
            b.contents = match idx {
                0 => {
                    let mut mbr = self.base.block(0);
                    mbr[454..458].copy_from_slice(&self.at.to_le_bytes());
                    mbr
                }
                n if n >= self.at => self.base.block(PART_LBA + (n - self.at)),
                _ => return Err(image::DiskError),
            };
        }
        Ok(())
    }

    fn write(
        &self,
        _: &[embedded_sdmmc::Block],
        _: embedded_sdmmc::BlockIdx,
    ) -> Result<(), image::DiskError> {
        Err(image::DiskError)
    }

    fn num_blocks(&self) -> Result<embedded_sdmmc::BlockCount, image::DiskError> {
        Ok(embedded_sdmmc::BlockCount(u32::MAX))
    }
}

impl chimera_fat::Medium for High {}

/// M7: a partition whose offset puts a file's blocks past u32::MAX refuses
/// the file as corrupt; its runs never name an LBA that wrapped.
#[test]
fn runs_past_the_last_lba_are_corrupt() {
    let (disk, vol) = card();
    let mut s = probed(&disk);
    let cluster = layout_of(&disk).cluster_bytes() as usize;
    s.write(vol, name(b"DATA"), &mut |w| w.put(&pattern(5, 2 * cluster)))
        .unwrap();
    let mut runs = Vec::new();
    s.runs(vol, name(b"DATA"), &mut |at, n| runs.push((at, n)))
        .unwrap();
    let first = runs[0].0 - PART_LBA;
    // The FAT and the root below the file's blocks still read; its blocks
    // land past u32::MAX.
    let at = u32::MAX - first + 1;
    let mut s = FatStore::new(High { base: disk, at });
    let vol = s.mount().unwrap();
    let mut got = Vec::new();
    assert_eq!(
        s.runs(vol, name(b"DATA"), &mut |at, n| got.push((at, n))),
        Err(StoreError::Corrupt)
    );
}

/// `/CHIMERA.BIN` is the one root file the store writes (ADR 0344), on
/// FAT16's fixed root and FAT32's cluster root alike; its runs read back
/// raw as the flasher reads them, and every other root name stays
/// read-only.
#[test]
fn the_bank1_image_is_the_one_root_file_written() {
    use chimera_hal::store::BANK1_IMAGE;
    for disk in [Rc::new(with_clusters(CLUSTERS, 7)), Rc::new(fat32(9))] {
        let mut store = probed(&disk);
        let vol = store.mount().unwrap();
        let cluster = layout_of(&disk).cluster_bytes() as usize;
        let body = pattern(5, 2 * cluster + 333);
        store
            .write(vol, BANK1_IMAGE, &mut |sink| sink.put(&body))
            .unwrap();
        let mut runs = Vec::new();
        let (len, _) = store
            .runs(vol, BANK1_IMAGE, &mut |at, blocks| runs.push((at, blocks)))
            .unwrap();
        assert_eq!(raw_runs(&disk, &runs, len), body);
        let other = FileName::new(Dir::Root, b"OTHER", b"BIN").unwrap();
        assert_eq!(
            store.write(vol, other, &mut |sink| sink.put(b"x")),
            Err(StoreError::ReadOnly)
        );
        assert_eq!(store.delete(vol, other), Err(StoreError::ReadOnly));
        store.delete(vol, BANK1_IMAGE).unwrap();
        assert_eq!(
            store.runs(vol, BANK1_IMAGE, &mut |_, _| {}).map(|_| ()),
            Err(StoreError::NotFound)
        );
    }
}

/// private #710: a partition table that claims blocks past the card's end
/// refuses the file that has them, alone: no re-init, and a file the card
/// holds whole still streams.
#[test]
fn runs_past_the_cards_end_are_corrupt_and_fault_nothing() {
    let (disk, vol) = card();
    let mut store = probed(&disk);
    let cluster = layout_of(&disk).cluster_bytes() as usize;
    for stem in [b"NEAR", b"FARX"] {
        store
            .write(vol, name(stem), &mut |sink| {
                sink.put(&pattern(5, 3 * cluster))
            })
            .unwrap();
    }
    let mut far = Vec::new();
    store
        .runs(vol, name(b"FARX"), &mut |at, len| far.push((at, len)))
        .unwrap();
    let (first, blocks) = far[0];
    for end in [first, first + 1, first + blocks - 1] {
        let short = RamDisk(RefCell::new(disk.0.borrow()[..end as usize].to_vec()));
        let mut store = probed(&Rc::new(short));
        let vol = store.mount().unwrap();
        assert!(
            Store::runs(&mut store, vol, name(b"NEAR")).is_ok(),
            "to {end}"
        );
        assert_eq!(
            store.runs(vol, name(b"FARX"), &mut |_, _| ()),
            Err(StoreError::Corrupt),
            "to {end}"
        );
        assert!(
            Store::runs(&mut store, vol, name(b"NEAR")).is_ok(),
            "to {end}"
        );
        assert_eq!(log(&store).reinits.get(), 0, "to {end}");
    }
}

/// A failed read of the last block is the file's only when the card is well:
/// a pulled card, and one that gives no block at all, fail as ever.
#[test]
fn a_probe_that_fails_for_the_card_is_no_files_fault() {
    let (disk, vol) = card();
    let mut store = probed(&disk);
    let cluster = layout_of(&disk).cluster_bytes() as usize;
    store
        .write(vol, name(b"GOOD"), &mut |sink| {
            sink.put(&pattern(5, cluster))
        })
        .unwrap();
    let runs = |store: &mut Probed<RamDisk>| store.runs(vol, name(b"GOOD"), &mut |_, _| ());
    runs(&mut store).unwrap();
    let reads = log(&store).reads.get();
    runs(&mut store).unwrap();
    // The probe is `runs`' last read.
    let probe = log(&store).reads.get() - reads;
    let fail_probe = |store: &Probed<RamDisk>| {
        let last = log(store).reads.get() + probe - 1;
        log(store).fail_past.set(Some(last));
    };
    // One bad read of a good block is tried again.
    log(&store)
        .fail_once
        .set(Some(log(&store).reads.get() + probe));
    assert!(runs(&mut store).is_ok());
    assert_eq!(log(&store).reinits.get(), 0);
    fail_probe(&store);
    log(&store).busy.set(true);
    assert_eq!(runs(&mut store), Err(StoreError::Busy));
    assert_eq!(log(&store).reinits.get(), 0, "the bus's, not the card's");
    log(&store).busy.set(false);
    fail_probe(&store);
    assert_eq!(runs(&mut store), Err(StoreError::Io));
    assert_eq!(log(&store).reinits.get(), 1, "a card's fault re-inits it");
    log(&store).fail_past.set(None);
    log(&store).absent.set(true);
    assert_eq!(runs(&mut store), Err(StoreError::NoCard));
}
