// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// `got` is `want`, after `reinits` re-inits.
fn check<D: BlockDevice<Error = DiskError>>(
    what: &str,
    got: Result<(), StoreError>,
    want: StoreError,
    s: &Probed<D>,
    reinits: u32,
) {
    assert_eq!(got, Err(want), "{what}");
    assert_eq!(log(s).reinits.get(), reinits, "{what}: reinits");
}

fn list<D: BlockDevice<Error = DiskError>>(
    s: &mut Probed<D>,
    vol: VolumeId,
) -> Result<(), StoreError> {
    s.list(vol, Dir::Chimera, &mut |_, _| {})
}

#[test]
fn error_mapping_table() {
    let (disk, vol) = card();
    fill(&disk, 0);
    let mut s = probed(&disk);
    let r = s.write(vol, name(b"NEW"), &mut |w| w.put(b"x")).map(|_| ());
    check("a full card", r, StoreError::Full, &s, 0);
    assert_eq!(list(&mut s, vol), Ok(()));

    let (disk, vol) = card();
    let mut s = probed(&disk);
    s.write(vol, name(b"DATA"), &mut |w| w.put(&[1; 3 * 512]))
        .unwrap();
    put(&disk, start(&disk, b"DATA    BIN") + 1, 0);
    let r = s.read(vol, name(b"DATA"), &mut Sink::default());
    check("a broken chain", r, StoreError::Corrupt, &s, 0);
    assert_eq!(list(&mut s, vol), Ok(()));

    let (disk, vol) = card();
    let mut s = probed(&disk);
    let r = s.read(vol, name(b"NOPE"), &mut Sink::default());
    check("no such file", r, StoreError::NotFound, &s, 0);
    assert_eq!(list(&mut s, vol), Ok(()));

    let (disk, vol) = card();
    let cut = Rc::new(CutDisk::new(copy(&disk), Cut::After(0)));
    let mut s = probed(&cut);
    let r = s.write(vol, name(b"NEW"), &mut |w| w.put(b"x")).map(|_| ());
    check("a cut card", r, StoreError::Io, &s, 1);
    assert_eq!(s.mount(), Ok(vol));
    assert_eq!(list(&mut s, vol), Ok(()));

    let (disk, vol) = card();
    let mut s = probed(&disk);
    log(&s).absent.set(true);
    check(
        "an empty slot",
        list(&mut s, vol),
        StoreError::NoCard,
        &s,
        1,
    );
    log(&s).absent.set(false);
    assert_eq!(list(&mut s, vol), Ok(()));

    let (_, vol) = card();
    let other = Rc::new(with_clusters(CLUSTERS, 8));
    let mut s = probed(&other);
    let now = probed(&other).mount().unwrap();
    check(
        "a swapped card",
        list(&mut s, vol),
        StoreError::VolumeChanged(now),
        &s,
        0,
    );
    assert_eq!(s.mount(), Ok(now));
    assert_eq!(s.make_dir(now, Dir::Chimera), Ok(()));
}

/// The two free clusters sit either side of a FAT sector boundary, so the
/// allocation of the second flushes the first's sector: the cut lands in
/// the allocator. A device error there is `Io`, never `Full`.
#[test]
fn alloc_device_error_is_io() {
    let (disk, vol) = card();
    fill(&disk, 0);
    put(&disk, 255, 0);
    put(&disk, 256, 0);
    let l = layout_of(&disk);
    let (fat1, _) = fats(&l);
    let dry = Rc::new(copy(&disk));
    let mut s = probed(&dry);
    s.write(vol, name(b"NEW"), &mut |w| w.put(&[1; 1024]))
        .unwrap();
    let writes = log(&s).writes.borrow().clone();
    let first_fat = writes
        .iter()
        .position(|&(b, _)| b == PART_LBA + fat1)
        .expect("a FAT write");
    assert!(
        writes[first_fat + 2..]
            .iter()
            .any(|&(b, _)| b == PART_LBA + fat1 + 1),
        "the second cluster's sector is written after"
    );

    let cut = Rc::new(CutDisk::new(copy(&disk), Cut::After(first_fat as u32)));
    let mut s = probed(&cut);
    assert_eq!(
        s.write(vol, name(b"NEW"), &mut |w| w.put(&[1; 1024])),
        Err(StoreError::Io)
    );
    assert_eq!(log(&s).reinits.get(), 1);
}

/// A data write fails while the FAT cache holds the new clusters: the
/// operation ends there, `Io`, and the change is dropped, never flushed
/// later. The card keeps an empty file and no lost cluster, and the next
/// operation works.
#[test]
fn a_device_error_drops_the_unflushed_fat_change() {
    let (disk, vol) = card();
    let before = free(&disk);
    let (fat1, _) = fats(&layout_of(&disk));
    let dry = Rc::new(copy(&disk));
    let mut s = probed(&dry);
    s.write(vol, name(b"NEW"), &mut |w| w.put(&[1; 1024]))
        .unwrap();
    let first_fat = log(&s)
        .writes
        .borrow()
        .iter()
        .position(|&(b, _)| b == PART_LBA + fat1)
        .expect("a FAT write");

    let cut = Rc::new(CutDisk::new(copy(&disk), Cut::After(first_fat as u32 - 1)));
    let mut s = probed(&cut);
    assert_eq!(
        s.write(vol, name(b"NEW"), &mut |w| w.put(&[1; 1024])),
        Err(StoreError::Io)
    );
    cut.cut.set(Cut::Never);
    assert_eq!(read_back(&mut s, vol, name(b"NEW")), []);
    assert_eq!(free(&cut.inner), before, "nothing reached the FAT");
    s.write(vol, name(b"NEW"), &mut |w| w.put(&[2; 1024]))
        .unwrap();
    assert_eq!(read_back(&mut s, vol, name(b"NEW")), [2; 1024]);
    assert!(fats_equal(&cut.inner));
}

/// `DATA.BIN` (3 clusters) and an empty `EMPTY.BIN`, then an overwrite of
/// `DATA` whose FAT 2 write fails after FAT 1's landed. Returns the store
/// that saw the failure, and the free counts before it.
fn failed_fat2_write() -> (Rc<RamDisk>, VolumeId, Probed<RamDisk>, (u32, u32)) {
    let (disk, vol) = card();
    let mut s = probed(&disk);
    s.write(vol, name(b"DATA"), &mut |w| w.put(&[1; 3 * 512]))
        .unwrap();
    s.write(vol, name(b"EMPTY"), &mut |_| Ok(())).unwrap();
    let before = free(&disk);
    let (_, fat2) = fats(&layout_of(&disk));
    let mut s = probed(&disk);
    log(&s).fail_write.set(Some(PART_LBA + fat2));
    assert_eq!(
        s.write(vol, name(b"DATA"), &mut |w| w.put(&[2; 2 * 512])),
        Err(StoreError::Io)
    );
    assert_eq!(log(&s).reinits.get(), 1);
    assert!(!fats_equal(&disk), "FAT 2 missed the change");
    log(&s).fail_write.set(None);
    (disk, vol, s, before)
}

/// FAT 1's write lands, FAT 2's fails: the op is `Io`, and the store keeps
/// the sector. A read sees FAT 1's volume, consistent (the file empty, its
/// old chain free), and writes nothing. The next op that changes the
/// volume first copies the sector from FAT 1 to FAT 2, even when its own
/// change is elsewhere: deleting an empty file touches no FAT entry.
#[test]
fn a_failed_fat2_write_is_healed_by_the_next_change() {
    let (disk, vol, mut s, before) = failed_fat2_write();
    let writes = log(&s).writes.borrow().len();
    assert_eq!(read_back(&mut s, vol, name(b"DATA")), []);
    assert_eq!(free(&disk).0, before.0 + 3, "FAT 1: the old chain is free");
    assert_eq!(
        log(&s).writes.borrow().len(),
        writes,
        "a read heals nothing"
    );

    s.delete(vol, name(b"EMPTY")).unwrap();
    assert!(fats_equal(&disk), "healed");
    assert_eq!(free(&disk), (before.0 + 3, before.0 + 3));
    consistent(&s);
    let writes = log(&s).writes.borrow().len();
    s.delete(vol, name(b"DATA")).unwrap();
    let fat2 = PART_LBA + fats(&layout_of(&disk)).1;
    assert!(
        log(&s).writes.borrow()[writes..]
            .iter()
            .all(|w| w.0 != fat2),
        "healed once"
    );
}

/// The kept sector is its volume's: a card with another id isn't touched,
/// and the record is dropped.
#[test]
fn a_stale_fat_sector_is_healed_on_its_own_volume_only() {
    let (disk, _, mut s, _) = failed_fat2_write();
    // The same image under another serial: another volume.
    disk.0.borrow_mut()[PART_LBA as usize][0x27] ^= 1;
    let other = s.mount().unwrap();
    s.delete(other, name(b"EMPTY")).unwrap();
    assert!(!fats_equal(&disk), "not healed on another volume");
    disk.0.borrow_mut()[PART_LBA as usize][0x27] ^= 1;
    let vol = s.mount().unwrap();
    s.write(vol, name(b"NEW"), &mut |_| Ok(())).unwrap();
    assert!(!fats_equal(&disk), "the record went with the other volume");
}

/// An overwrite of a 3-cluster file with 2: the entry's reset comes before
/// any FAT write, each FAT sector goes to FAT 1 then FAT 2, and the entry's
/// final write comes after all of them.
#[test]
fn write_order_is_cut_safe() {
    let (disk, vol) = card();
    probed(&disk)
        .write(vol, name(b"DATA"), &mut |w| w.put(&[1; 3 * 512]))
        .unwrap();
    let before = copy(&disk);
    let (eb, at) = entry(&disk, b"DATA    BIN");
    let (fat1, fat2) = fats(&layout_of(&disk));
    let size = fat2 - fat1;
    let mut s = probed(&disk);
    s.write(vol, name(b"DATA"), &mut |w| w.put(&[2; 2 * 512]))
        .unwrap();
    let w: Vec<u32> = log(&s).writes.borrow().iter().map(|&(b, _)| b).collect();
    let is_fat = |b: u32| (PART_LBA + fat1..PART_LBA + fat2 + size).contains(&b);
    let fat: Vec<usize> = (0..w.len()).filter(|&i| is_fat(w[i])).collect();
    assert_eq!(w[0], eb, "the entry is reset first: {w:?}");
    assert_eq!(w[w.len() - 1], eb, "and set last: {w:?}");
    assert_eq!(fat.len(), 4, "the free, then the new chain: {w:?}");
    for pair in fat.chunks(2) {
        assert_eq!(pair[1], pair[0] + 1, "{w:?}");
        assert_eq!(w[pair[1]], w[pair[0]] + size, "FAT 1 then FAT 2: {w:?}");
    }
    assert!(fat[0] > 0 && fat[3] < w.len() - 1, "{w:?}");

    // Cut after the reset: an empty file, no chain.
    let cut = Rc::new(CutDisk::new(before, Cut::After(1)));
    let mut s = probed(&cut);
    assert_eq!(
        s.write(vol, name(b"DATA"), &mut |w| w.put(&[2; 2 * 512])),
        Err(StoreError::Io)
    );
    let e = cut.inner.block(eb);
    assert_eq!(e[at + 26..at + 32], [0; 6], "start 0, length 0");
}
