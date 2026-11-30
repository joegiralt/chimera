// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn fill_until_full_stays_in_the_partition() {
    let images = [
        ("FAT16, 4 085 clusters", with_clusters(4_085, 1)),
        ("FAT16, 5 000 clusters", with_clusters(5_000, 1)),
        ("FAT32, 66 000 clusters", fat32(1)),
    ];
    for (what, image) in images {
        let l = layout_of(&image);
        let per_sector = match l.kind() {
            FsKind::Fat16 => 256,
            FsKind::Fat32 => 128,
        };
        assert_ne!(
            (l.clusters() + 2) % per_sector,
            0,
            "{what}: a partial last FAT sector"
        );
        let disk = Rc::new(image);
        let mut s = probed(&disk);
        let vol = s.mount().unwrap();
        s.make_dir(vol, Dir::Chimera).unwrap();
        let cluster = l.cluster_bytes() as usize;
        // Most of the card in one file, so the fill is quick.
        let blocks = (l.clusters() - 400) * l.blocks_per_cluster();
        s.write(vol, name(b"BIG"), &mut |w| {
            (0..blocks).try_for_each(|_| w.put(&[1; 512]))
        })
        .unwrap();
        let mut i = 0;
        let (last, body) = loop {
            let body = pattern(i as u8, 2 * cluster);
            let f = name(format!("F{i}").as_bytes());
            match s.write(vol, f, &mut |w| w.put(&body)) {
                Ok(n) => assert_eq!(n as usize, body.len(), "{what}"),
                Err(StoreError::Full) => break (f, body),
                Err(e) => panic!("{what}: {e:?}"),
            }
            i += 1;
        };
        assert_eq!(
            free(&disk),
            (0, 0),
            "{what}: Full only once no cluster is free"
        );
        let got = read_back(&mut s, vol, last);
        assert!(
            body.starts_with(&got),
            "{what}: the partial file keeps its bytes"
        );
        consistent(&s);
        s.delete(vol, name(b"F0")).unwrap();
        let again = pattern(99, 2 * cluster);
        s.write(vol, name(b"AGAIN"), &mut |w| w.put(&again))
            .unwrap();
        assert_eq!(read_back(&mut s, vol, name(b"AGAIN")), again, "{what}");
        consistent(&s);
    }
}

/// One free cluster: a 2-cluster write takes it, keeps its bytes and is
/// `Full`; deleting that file gives the cluster back; a 1-cluster write then
/// takes it and a 1 B write is `Full`, leaking nothing.
#[test]
fn last_free_cluster_is_used() {
    let (disk, vol) = card();
    fill(&disk, 1);
    let mut s = probed(&disk);
    let body = pattern(1, 2 * 512);
    assert_eq!(
        s.write(vol, name(b"PART"), &mut |w| w.put(&body)),
        Err(StoreError::Full)
    );
    assert_eq!(read_back(&mut s, vol, name(b"PART")), body[..512]);
    assert_eq!(free(&disk), (0, 0));
    s.delete(vol, name(b"PART")).unwrap();
    assert_eq!(free(&disk), (1, 1), "no leak");

    assert_eq!(
        s.write(vol, name(b"ONE"), &mut |w| w.put(&[1; 512])),
        Ok(512)
    );
    assert_eq!(free(&disk), (0, 0));
    assert_eq!(
        s.write(vol, name(b"TWO"), &mut |w| w.put(b"x")),
        Err(StoreError::Full)
    );
    s.delete(vol, name(b"TWO")).unwrap();
    assert_eq!(free(&disk), (0, 0), "no leak");
    assert_eq!(read_back(&mut s, vol, name(b"ONE")), [1; 512]);
    consistent(&s);
}

#[test]
fn delete_frees_the_chain_in_every_fat() {
    for image in [fat16(16_384, 1), fat32(1)] {
        let disk = Rc::new(image);
        let mut s = probed(&disk);
        let vol = s.mount().unwrap();
        s.make_dir(vol, Dir::Chimera).unwrap();
        let fat = fat_region(&disk);
        let before = free(&disk);
        s.write(vol, name(b"DATA"), &mut |w| w.put(&pattern(1, 5_000)))
            .unwrap();
        let n = 5_000u32.div_ceil(layout_of(&disk).cluster_bytes());
        assert_eq!(free(&disk), (before.0 - n, before.1 - n));
        s.delete(vol, name(b"DATA")).unwrap();
        assert_eq!(free(&disk), before);
        assert!(fat_region(&disk) == fat, "both FATs as before");
        consistent(&s);
    }
}

#[test]
fn overwrite_frees_the_old_chain() {
    let (disk, vol) = card();
    let mut s = probed(&disk);
    let before = free(&disk);
    s.write(vol, name(b"DATA"), &mut |w| w.put(&pattern(1, 5_000)))
        .unwrap();
    s.write(vol, name(b"DATA"), &mut |w| w.put(&[9; 10]))
        .unwrap();
    assert_eq!(free(&disk), (before.0 - 1, before.1 - 1));
    assert_eq!(read_back(&mut s, vol, name(b"DATA")), [9; 10]);
    consistent(&s);
}

/// A fresh store (no hint) takes an overwritten file's clusters back in the
/// same order: the FAT ends as it began, and no sector is rewritten
/// unchanged on the way.
#[test]
fn overwrite_in_place_rewrites_no_fat_sector_unchanged() {
    let (disk, vol) = card();
    probed(&disk)
        .write(vol, name(b"DATA"), &mut |w| w.put(&[1; 3 * 512]))
        .unwrap();
    let (fat, first) = (fat_region(&disk), start(&disk, b"DATA    BIN"));
    let mut s = probed(&disk);
    s.write(vol, name(b"DATA"), &mut |w| w.put(&[2; 3 * 512]))
        .unwrap();
    assert_eq!(start(&disk, b"DATA    BIN"), first, "the same clusters");
    assert!(fat_region(&disk) == fat, "the same FAT");
    consistent(&s);
}

#[test]
fn read_only_ops_write_nothing() {
    for image in [fat16(16_384, 1), fat32_counted(1)] {
        let disk = Rc::new(image);
        let vol = {
            let mut s = probed(&disk);
            let vol = s.mount().unwrap();
            s.make_dir(vol, Dir::Chimera).unwrap();
            s.write(vol, name(b"DATA"), &mut |w| w.put(&pattern(1, 3_000)))
                .unwrap();
            vol
        };
        let mut s = probed(&disk);
        let other = VolumeId {
            serial: vol.serial ^ 1,
            ..vol
        };
        let in_projects = FileName::new(Dir::Projects, b"A", b"CHP").unwrap();
        let (data, nope) = (name(b"DATA"), name(b"NOPE"));
        let changed = Err(StoreError::VolumeChanged(vol));
        assert_eq!(s.mount(), Ok(vol));
        assert_eq!(s.list(vol, Dir::Chimera, &mut |_, _| {}), Ok(()));
        assert_eq!(read_back(&mut s, vol, data), pattern(1, 3_000));
        assert_eq!(s.make_dir(vol, Dir::Chimera), Ok(()), "made already");
        let not_found = Err(StoreError::NotFound);
        assert_eq!(s.list(vol, Dir::Projects, &mut |_, _| {}), not_found);
        assert_eq!(s.read(vol, nope, &mut Sink::default()), not_found);
        assert_eq!(
            s.write(vol, in_projects, &mut |w| w.put(b"x")),
            Err(StoreError::NotFound)
        );
        assert_eq!(s.delete(vol, nope), not_found);
        assert_eq!(s.make_dir(vol, Dir::Chimera), Ok(()));
        // The card isn't `other`.
        let mut s2 = probed(&disk);
        assert_eq!(s2.list(other, Dir::Chimera, &mut |_, _| {}), changed);
        assert_eq!(s2.read(other, data, &mut Sink::default()), changed);
        assert_eq!(
            s2.write(other, data, &mut |w| w.put(b"x")).map(|_| ()),
            changed
        );
        assert_eq!(s2.delete(other, data), changed);
        assert_eq!(s2.make_dir(other, Dir::Sounds), changed);
        assert_eq!(
            *log(&s).writes.borrow(),
            [],
            "{:?}",
            layout_of(&disk).kind()
        );
        assert_eq!(
            *log(&s2).writes.borrow(),
            [],
            "{:?}",
            layout_of(&disk).kind()
        );
    }
}

#[test]
fn fsinfo_is_written_at_most_once() {
    let fsi = PART_LBA + 1;
    let mut want = fat32_counted(1).block(fsi);
    want[488..492].fill(0xFF);
    let cards = suite(fat32_counted);
    assert_eq!(cards.len(), 3);
    for (i, (disk, log)) in cards.iter().enumerate() {
        let writes = log.writes.borrow();
        assert_eq!(writes.iter().filter(|w| w.0 == fsi).count(), 1, "card {i}");
        assert_eq!(writes[0].0, fsi, "card {i}: before anything else");
        assert_eq!(
            disk.block(fsi),
            want,
            "card {i}: only the free count changes"
        );
    }
    for (i, (_, log)) in suite(fat32).iter().enumerate() {
        let writes = log.writes.borrow();
        assert!(
            !writes.is_empty() && writes.iter().all(|w| w.0 != fsi),
            "card {i}: unknown already"
        );
    }
}

#[test]
fn bad_fsinfo_is_left_alone() {
    let fsi = PART_LBA + 1;
    let bad = |serial| {
        let d = fat32_counted(serial);
        d.0.borrow_mut()[fsi as usize][..4].fill(0);
        d
    };
    let was = bad(1).block(fsi);
    for (i, (disk, log)) in suite(bad).iter().enumerate() {
        assert!(log.writes.borrow().iter().all(|w| w.0 != fsi), "card {i}");
        assert_eq!(disk.block(fsi), was, "card {i}");
    }

    let clusters = layout_of(&fat32(1)).clusters();
    for (what, next) in [
        ("1", 1),
        ("count + 2", clusters + 2),
        ("the root's cluster", 2),
    ] {
        let disk = Rc::new(fat32(1));
        disk.0.borrow_mut()[fsi as usize][492..496].copy_from_slice(&u32::to_le_bytes(next));
        let mut s = probed(&disk);
        let vol = s.mount().unwrap();
        s.make_dir(vol, Dir::Chimera).unwrap();
        for (i, f) in [name(b"A"), name(b"B")].into_iter().enumerate() {
            s.write(vol, f, &mut |w| w.put(&pattern(i as u8, 5_000)))
                .unwrap();
        }
        for (i, f) in [name(b"A"), name(b"B")].into_iter().enumerate() {
            assert_eq!(read_back(&mut s, vol, f), pattern(i as u8, 5_000), "{what}");
        }
        let used = 1 + 1 + 2 * 10;
        assert_eq!(free(&disk).0, clusters - used, "{what}");
        consistent(&s);
    }
}

/// private #769: `make_room` puts a file where it fits in one run, past free
/// clusters too scattered to hold it; without it, it takes those.
#[test]
fn make_room_lays_a_file_out_in_one_run() {
    for image in [with_clusters(4_085, 1), fat32(1)] {
        let disk = Rc::new(image);
        let mut store = probed(&disk);
        let vol = store.mount().unwrap();
        store.make_dir(vol, Dir::Chimera).unwrap();
        store.make_dir(vol, Dir::Projects).unwrap();
        let layout = layout_of(&disk);
        // Every other cluster taken, as far as a gap of 40 and one of 100.
        let gaps = [200..240u32, 500..600];
        for cluster_at in (20..700).filter(|cluster_at| {
            cluster_at % 2 == 0 && !gaps.iter().any(|gap| gap.contains(cluster_at))
        }) {
            put(&disk, cluster_at, layout.end_mark() - 8);
        }
        let cluster = layout.cluster_bytes() as usize;
        for (clusters, room, want) in [(100, false, 2..200), (90, true, 1..2), (40, true, 1..2)] {
            let body = pattern(7, clusters * cluster - 9);
            let mut store = probed(&disk);
            let vol = store.mount().unwrap();
            if room {
                store
                    .make_room(vol, name(b"ROOM"), Bytes::new(body.len() as u32))
                    .unwrap();
            }
            store
                .write(vol, name(b"ROOM"), &mut |sink| sink.put(&body))
                .unwrap();
            let mut runs = 0;
            store
                .runs(vol, name(b"ROOM"), &mut |_, _| runs += 1)
                .unwrap();
            assert!(want.contains(&runs), "{clusters} clusters: {runs} runs");
            assert_eq!(read_back(&mut store, vol, name(b"ROOM")), body);
            store.delete(vol, name(b"ROOM")).unwrap();
            consistent(&store);
        }
    }
}

/// No row is long enough: the longest one seen, and the write still lands;
/// a full card refuses as ever.
#[test]
fn make_room_on_a_crowded_card_takes_the_longest_row() {
    let disk = Rc::new(with_clusters(4_085, 1));
    let mut store = probed(&disk);
    let vol = store.mount().unwrap();
    store.make_dir(vol, Dir::Chimera).unwrap();
    store.make_dir(vol, Dir::Projects).unwrap();
    let layout = layout_of(&disk);
    let cluster = layout.cluster_bytes() as usize;
    for cluster_at in (20..layout.clusters() + 2)
        .filter(|cluster_at| cluster_at % 3 == 0 && !(900..930).contains(cluster_at))
    {
        put(&disk, cluster_at, layout.end_mark() - 8);
    }
    let body = pattern(8, 50 * cluster);
    store
        .make_room(vol, name(b"ROOM"), Bytes::new(body.len() as u32))
        .unwrap();
    store
        .write(vol, name(b"ROOM"), &mut |sink| sink.put(&body))
        .unwrap();
    let mut first = None;
    store
        .runs(vol, name(b"ROOM"), &mut |_, len| {
            _ = first.get_or_insert(len)
        })
        .unwrap();
    assert!(first.unwrap() >= 30 * layout.blocks_per_cluster());
    assert_eq!(read_back(&mut store, vol, name(b"ROOM")), body);
    fill(&disk, 0);
    store.make_room(vol, name(b"ROOM"), Bytes::new(1)).unwrap();
    assert_eq!(
        store.write(vol, name(b"MORE"), &mut |sink| sink.put(&[1; 512])),
        Err(StoreError::Full)
    );
}

/// The delete-and-put-again case: a row free on both sides of where the
/// allocator stands is one row.
#[test]
fn make_room_joins_a_row_across_the_hint() {
    let disk = Rc::new(with_clusters(4_085, 1));
    let mut store = probed(&disk);
    let vol = store.mount().unwrap();
    store.make_dir(vol, Dir::Chimera).unwrap();
    store.make_dir(vol, Dir::Projects).unwrap();
    let layout = layout_of(&disk);
    let cluster = layout.cluster_bytes() as usize;
    // Nothing free but a row of 80.
    for at in (20..layout.clusters() + 2).filter(|at| !(900..980).contains(at)) {
        put(&disk, at, layout.end_mark() - 8);
    }
    let mut store = probed(&disk);
    let vol = store.mount().unwrap();
    let body = |clusters: usize| pattern(9, clusters * cluster);
    store
        .make_room(vol, name(b"ROOM"), Bytes::new(body(40).len() as u32))
        .unwrap();
    store
        .write(vol, name(b"ROOM"), &mut |sink| sink.put(&body(40)))
        .unwrap();
    store.delete(vol, name(b"ROOM")).unwrap();
    // The allocator now stands in the row's middle.
    store
        .make_room(vol, name(b"ROOM"), Bytes::new(body(80).len() as u32))
        .unwrap();
    store
        .write(vol, name(b"ROOM"), &mut |sink| sink.put(&body(80)))
        .unwrap();
    let mut runs = 0;
    store
        .runs(vol, name(b"ROOM"), &mut |_, _| runs += 1)
        .unwrap();
    assert_eq!(runs, 1);
}

/// A file in as many clusters as a stream takes runs streams anywhere: the
/// FAT is not searched for it.
#[test]
fn make_room_reads_no_fat_for_a_file_of_few_clusters() {
    let disk = Rc::new(with_clusters(4_085, 1));
    let mut store = probed(&disk);
    let vol = store.mount().unwrap();
    let cluster = layout_of(&disk).cluster_bytes();
    let reads = |store: &mut Probed<RamDisk>, clusters: u32| {
        let before = log(store).reads.get();
        store
            .make_room(vol, name(b"ROOM"), Bytes::new(clusters * cluster))
            .unwrap();
        log(store).reads.get() - before
    };
    // Block 0 and the volume's first, as every operation reads.
    let few = reads(&mut store, 32);
    assert_eq!(few, 2);
    let searched = reads(&mut store, 33);
    // Nor past its time, on a card this slow: the file's look-up alone.
    log(&store).elapsed.set(2_000);
    let late = reads(&mut store, 33);
    assert!(few < late && late < searched, "{few} {late} {searched}");
}

/// A sealed file is there already, in however many runs: not searched for.
#[test]
fn make_room_passes_a_sealed_file_by() {
    let disk = Rc::new(with_clusters(4_085, 1));
    let mut store = probed(&disk);
    let vol = store.mount().unwrap();
    store.make_dir(vol, Dir::Chimera).unwrap();
    store.make_dir(vol, Dir::Tapes).unwrap();
    let layout = layout_of(&disk);
    // Every other cluster taken to the end: 40 runs, and a search that
    // reads all of the FAT.
    for at in (20..layout.clusters() + 2).filter(|at| at % 2 == 0) {
        put(&disk, at, layout.end_mark() - 8);
    }
    let mut store = probed(&disk);
    let vol = store.mount().unwrap();
    let file = FileName::new(Dir::Tapes, b"0BADF00D", b"SRC").unwrap();
    let body = pattern(3, 60 * layout.cluster_bytes() as usize);
    store.write(vol, file, &mut |sink| sink.put(&body)).unwrap();
    let mut runs = 0;
    store.runs(vol, file, &mut |_, _| runs += 1).unwrap();
    assert!(runs > 32, "{runs}");
    let reads = |store: &mut Probed<RamDisk>| {
        let before = log(store).reads.get();
        let bytes = Bytes::new(body.len() as u32);
        store.make_room(vol, file, bytes).unwrap();
        log(store).reads.get() - before
    };
    let searched = reads(&mut store);
    Store::seal(&mut store, vol, file).unwrap();
    let passed_by = reads(&mut store);
    assert!(passed_by + 10 < searched, "{passed_by} of {searched}");
}
