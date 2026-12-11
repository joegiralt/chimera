// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn the_bench_dir_lives_under_chimera() {
    let (disk, vol) = card();
    let mut s = probed(&disk);
    let f = FileName::new(Dir::Bench, b"CARDTEST", b"BIN").unwrap();
    s.make_dir(vol, Dir::Bench).unwrap();
    s.write(vol, f, &mut |w| w.put(b"x")).unwrap();
    assert_eq!(read_back(&mut s, vol, f), b"x");
    entry(&disk, b"BENCH      ");
}

#[test]
fn free_bytes_counts_free_clusters() {
    let (disk, vol) = card();
    let cluster = u64::from(layout_of(&disk).cluster_bytes());
    let mut s = probed(&disk);
    assert_eq!(s.free_bytes(vol), Ok(u64::from(free(&disk).0) * cluster));
    fill(&disk, 3);
    assert_eq!(s.free_bytes(vol), Ok(3 * cluster));
}

#[test]
fn aim_puts_the_next_file_there() {
    let (disk, vol) = card();
    let clusters = layout_of(&disk).clusters();
    let mut s = probed(&disk);
    s.aim(vol, 750).unwrap();
    s.write(vol, name(b"FAR"), &mut |w| w.put(&pattern(5, 600)))
        .unwrap();
    let at = start(&disk, b"FAR     BIN");
    assert!(
        at >= 2 + clusters * 3 / 4 && at < 2 + clusters * 3 / 4 + 4,
        "{at}"
    );
    s.aim(vol, 1_000).unwrap();
    s.write(vol, name(b"END"), &mut |w| w.put(&pattern(6, 600)))
        .unwrap();
    assert!(
        start(&disk, b"END     BIN") >= at,
        "the last cluster, or wrapped past it"
    );
    assert_eq!(read_back(&mut s, vol, name(b"FAR")), pattern(5, 600));
}

#[test]
fn remove_dir_takes_only_an_empty_one() {
    for (what, img) in [("FAT16", with_clusters(CLUSTERS, 7)), ("FAT32", fat32(7))] {
        let disk = Rc::new(img);
        let mut s = probed(&disk);
        let vol = s.mount().unwrap();
        s.make_dir(vol, Dir::Chimera).unwrap();
        let before = free(&disk);
        let f = FileName::new(Dir::Bench, b"CARD0", b"BIN").unwrap();
        s.make_dir(vol, Dir::Bench).unwrap();
        s.write(vol, f, &mut |w| w.put(&pattern(1, 3_000))).unwrap();
        assert_eq!(
            s.remove_dir(vol, Dir::Bench),
            Ok(false),
            "{what}: holds CARD0"
        );
        s.delete(vol, f).unwrap();
        assert_eq!(s.remove_dir(vol, Dir::Bench), Ok(true), "{what}");
        assert_eq!(free(&disk), before, "{what}: every cluster back");
        assert_eq!(
            s.remove_dir(vol, Dir::Bench),
            Err(StoreError::NotFound),
            "{what}"
        );
        consistent(&s);
        s.make_dir(vol, Dir::Bench).unwrap();
        s.write(vol, f, &mut |w| w.put(b"again")).unwrap();
        assert_eq!(read_back(&mut s, vol, f), b"again", "{what}");
    }
}

/// A piece of `len` bytes at `off`, as `CardImage` reads one.
fn piece<S: Store>(
    store: &mut S,
    vol: VolumeId,
    file: FileName,
    off: usize,
    len: usize,
) -> Vec<u8> {
    struct Take(usize, Vec<u8>);
    impl chimera_hal::store::ReadSink for Take {
        fn begin(&mut self, _: u32) -> core::ops::ControlFlow<()> {
            core::ops::ControlFlow::Continue(())
        }
        fn chunk(&mut self, bytes: &[u8]) -> core::ops::ControlFlow<()> {
            let taken = bytes.len().min(self.0 - self.1.len());
            self.1.extend_from_slice(&bytes[..taken]);
            if self.1.len() == self.0 {
                core::ops::ControlFlow::Break(())
            } else {
                core::ops::ControlFlow::Continue(())
            }
        }
    }
    let mut take = Take(len, Vec::new());
    store.read_at(vol, file, off as u32, &mut take).unwrap();
    take.1
}

/// A read resumes where the last stopped (private #533), and only then:
/// pieces forward, back, of another file between, and after the file is
/// written again, are each the file's bytes as it is.
#[test]
fn a_read_resumes_only_where_the_last_stopped() {
    let disk = Rc::new(fat16(16_384, 1));
    let mut store = probed(&disk);
    let vol = store.mount().unwrap();
    store.make_dir(vol, Dir::Chimera).unwrap();
    let (file_a, file_b) = (pattern(5, 9_000), pattern(9, 6_000));
    store
        .write(vol, name(b"A"), &mut |writer| writer.put(&file_a))
        .unwrap();
    store
        .write(vol, name(b"B"), &mut |writer| writer.put(&file_b))
        .unwrap();
    for (off, len) in [
        (0, 700),
        (700, 1_300),
        (2_000, 512),
        (2_512, 4_000),
        (100, 50),
        (8_000, 1_000),
    ] {
        assert_eq!(
            piece(&mut store, vol, name(b"A"), off, len),
            file_a[off..off + len],
            "A at {off}"
        );
    }
    assert_eq!(
        piece(&mut store, vol, name(b"A"), 3_000, 600),
        file_a[3_000..3_600]
    );
    assert_eq!(
        piece(&mut store, vol, name(b"B"), 3_600, 600),
        file_b[3_600..4_200],
        "B between"
    );
    assert_eq!(
        piece(&mut store, vol, name(b"A"), 3_600, 600),
        file_a[3_600..4_200]
    );
    let again = pattern(7, 9_000);
    store
        .write(vol, name(b"A"), &mut |writer| writer.put(&again))
        .unwrap();
    assert_eq!(
        piece(&mut store, vol, name(b"A"), 4_200, 600),
        again[4_200..4_800],
        "written again"
    );
}

/// TAPE Task 17: `read_at(off)` streams `read()[off..]`, its `begin` that
/// length, for offsets across block and cluster edges; past the end, none.
#[test]
fn read_at_matches_read() {
    struct Begun(u32, Vec<u8>);
    impl chimera_hal::store::ReadSink for Begun {
        fn begin(&mut self, len: u32) -> core::ops::ControlFlow<()> {
            self.0 = len;
            core::ops::ControlFlow::Continue(())
        }
        fn chunk(&mut self, b: &[u8]) -> core::ops::ControlFlow<()> {
            self.1.extend_from_slice(b);
            core::ops::ControlFlow::Continue(())
        }
    }
    for image in [fat16(16_384, 1), fat32_counted(1)] {
        let disk = Rc::new(image);
        let mut s = probed(&disk);
        let vol = s.mount().unwrap();
        s.make_dir(vol, Dir::Chimera).unwrap();
        let body = pattern(3, 9_000);
        s.write(vol, name(b"DATA"), &mut |w| w.put(&body)).unwrap();
        let whole = read_back(&mut s, vol, name(b"DATA"));
        assert_eq!(whole, body);
        let cluster = layout_of(&disk).cluster_bytes() as usize;
        let mut offs = vec![0, 1, 511, 512, 513, 4_095, 4_096, 8_999, 9_000, 9_500];
        for c in [cluster, 2 * cluster] {
            offs.extend([c - 1, c, c + 1].into_iter().filter(|&o| o < 9_000));
        }
        for off in offs {
            let mut got = Begun(u32::MAX, Vec::new());
            s.read_at(vol, name(b"DATA"), off as u32, &mut got).unwrap();
            let want = whole.get(off..).unwrap_or_default();
            assert_eq!(got.0 as usize, want.len(), "begin at {off}");
            assert_eq!(got.1, want, "bytes at {off}");
        }
    }
}
