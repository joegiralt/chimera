// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// FAT 1's chains, as the card's directory tree names them: each one held
/// and ended, and no cluster in two (no cross-link, no loop). `None` if the
/// card doesn't mount.
fn sound(disk: &Overlay) -> Option<bool> {
    let p = first_partition(&disk.block(0)?).ok()?;
    let (l, _) = layout(&disk.block(p.lba)?, p).ok()?;
    Some(walk(disk, p.lba, &l).is_some())
}

/// `None` at the first unsound chain.
fn walk(disk: &Overlay, lba: u32, l: &Layout) -> Option<()> {
    let block = |b: u32| disk.block(lba.checked_add(b)?);
    let mut seen = HashSet::new();
    // A chain's blocks, its clusters marked seen.
    let mut chain = |start: u32| -> Option<Vec<u32>> {
        let (mut c, mut blocks) = (start, Vec::new());
        loop {
            if !seen.insert(c) {
                return None;
            }
            let first = l.cluster_block(c)?;
            blocks.extend(first..first + l.blocks_per_cluster());
            match l.link(&block(l.fat_block(c))?, c) {
                Link::End => return Some(blocks),
                Link::Next(next) => c = next,
                Link::Broken => return None,
            }
        }
    };
    let mut dirs = vec![match l.root() {
        Root::Fixed { first, blocks } => (first..first + blocks).collect(),
        Root::Cluster(c) => chain(c)?,
    }];
    while let Some(blocks) = dirs.pop() {
        'dir: for b in blocks {
            for raw in block(b)?.as_chunks::<32>().0 {
                match parse(raw, l.kind()) {
                    Slot::End => break 'dir,
                    Slot::File(e) if e.start != 0 => _ = chain(e.start)?,
                    Slot::Dir(e) => dirs.push(chain(e.start)?),
                    _ => {}
                }
            }
        }
    }
    Some(())
}

/// `seeds` seeds of 1-8 byte mutations in the MBR, the boot sector,
/// FSInfo, FAT 1, FAT 2, the FAT's last sector, the root and `/CHIMERA`,
/// then every operation, on an `Overlay` of `image`. Nothing panics or
/// loops, every write is in the partition, and a card whose chains were
/// sound (`sound`) still has sound chains after.
fn fuzz(what: &str, image: RamDisk, seeds: u64) {
    let base = Rc::new(image);
    let vol = {
        let mut s = probed(&base);
        let vol = s.mount().unwrap();
        s.make_dir(vol, Dir::Chimera).unwrap();
        s.write(vol, name(b"DATA"), &mut |w| w.put(&[0xA5; 3 * 512]))
            .unwrap();
        vol
    };
    let l = layout_of(&base);
    let (fat1, fat2) = fats(&l);
    let chimera = l.cluster_block(start(&base, b"CHIMERA    ")).unwrap();
    let mut targets = vec![
        0,
        PART_LBA,
        PART_LBA + fat1,
        PART_LBA + fat2,
        PART_LBA + l.fat_block(l.clusters() + 1),
        root_block(&base),
        PART_LBA + chimera,
    ];
    targets.extend(l.fs_info().map(|b| PART_LBA + b));
    let (mut wrote, mut sound_seeds) = (0, 0);
    for seed in 1..=seeds {
        let mut rng = XorShift(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let disk = Rc::new(Overlay::new(&base));
        for _ in 0..1 + rng.below(8) {
            let blk = targets[rng.below(targets.len())];
            disk.poke(blk, rng.below(512), rng.next() as u8);
        }
        // The partition the operations can accept.
        let bounds = disk.block(0).and_then(|mbr| {
            let p = first_partition(&mbr).ok()?;
            let (l, _) = layout(&disk.block(p.lba)?, p).ok()?;
            Some(u64::from(p.lba)..u64::from(p.lba) + u64::from(l.blocks()))
        });
        let was_sound = sound(&disk);
        let mut s = probed(&disk);
        let run = catch_unwind(AssertUnwindSafe(|| {
            let vol = s.mount().unwrap_or(vol);
            let _ = s.list(vol, Dir::Chimera, &mut |_, _| {});
            let _ = s.read(vol, name(b"DATA"), &mut Sink::default());
            let _ = s.write(vol, name(b"NEW"), &mut |w| w.put(&[0x5A; 700]));
            let _ = s.delete(vol, name(b"DATA"));
            let _ = s.make_dir(vol, Dir::Projects);
            let _ = s.write(vol, name(b"DATA"), &mut |w| w.put(&[0x3C; 1_500]));
        }));
        assert!(run.is_ok(), "{what}: seed {seed} panicked");
        if was_sound == Some(true) {
            sound_seeds += 1;
            assert_eq!(
                sound(&disk),
                Some(true),
                "{what}: seed {seed} broke FAT 1's chains"
            );
        }
        let writes = log(&s).writes.borrow();
        for &(lba, _) in writes.iter() {
            let inside = bounds.as_ref().is_some_and(|r| r.contains(&u64::from(lba)));
            assert!(
                inside && lba >= PART_LBA,
                "{what}: seed {seed} wrote block {lba}, outside {bounds:?}"
            );
        }
        wrote += u64::from(!writes.is_empty());
    }
    assert!(
        wrote > seeds / 2,
        "{what}: {wrote} of {seeds} seeds still write"
    );
    assert!(
        sound_seeds > seeds * 3 / 4,
        "{what}: {sound_seeds} of {seeds} seeds start sound"
    );
}

#[test]
fn mutated_images_never_panic() {
    fuzz("FAT16", with_clusters(CLUSTERS, 7), 2_000);
    fuzz("FAT32", fat32(1), 500);
}

#[test]
fn error_calls_reinit() {
    let (disk, vol) = card();
    let cut = Rc::new(CutDisk::new(copy(&disk), Cut::After(0)));
    let mut s = probed(&cut);
    assert_eq!(
        s.write(vol, name(b"F"), &mut |w| w.put(b"x")),
        Err(StoreError::Io)
    );
    assert_eq!(log(&s).reinits.get(), 1);
    assert_eq!(s.mount(), Ok(vol));
}

/// Review Focus 4: a card swapped while idle fails the first read.
#[test]
fn mount_retries_once_after_reinit() {
    let (disk, vol) = card();
    let mut s = probed(&disk);
    log(&s).fail_reads.set(1);
    assert_eq!(s.mount(), Ok(vol));
    assert_eq!(log(&s).reinits.get(), 1);

    let mut s = probed(&disk);
    log(&s).fail_reads.set(2);
    assert_eq!(s.mount(), Err(StoreError::Io));
    assert_eq!(
        log(&s).reinits.get(),
        2,
        "the retry's own error re-inits too"
    );
    assert_eq!(log(&s).reads.get(), 2, "no third read");
}

/// After a stream read fault the card is re-inited before the mount,
/// even though its first read would have answered.
#[test]
fn recover_reinits_then_mounts() {
    let (disk, vol) = card();
    let mut s = probed(&disk);
    assert_eq!(s.recover(), Ok(vol));
    assert_eq!(log(&s).reinits.get(), 1);
}

/// Review Focus 2's torn truncate: an old length over a short chain.
#[test]
fn chain_errors_read_as_corrupt() {
    let (disk, vol) = card();
    let mut s = probed(&disk);
    s.write(vol, name(b"TORN"), &mut |w| w.put(&[3; 512]))
        .unwrap();
    let (b, at) = entry(&disk, b"TORN    BIN");
    disk.0.borrow_mut()[b as usize][at + 28..at + 32].copy_from_slice(&(3 * 512u32).to_le_bytes());
    assert_eq!(
        s.read(vol, name(b"TORN"), &mut Sink::default()),
        Err(StoreError::Corrupt)
    );
    assert_eq!(log(&s).reinits.get(), 0);
}
