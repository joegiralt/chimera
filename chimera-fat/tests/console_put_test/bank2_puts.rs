// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const BANK2: &str = "/CHIMERA/SYSTEM/BANK2.BK2";

fn bank2_file() -> FileName {
    FileName::new(Dir::System, b"BANK2", b"BK2").unwrap()
}

fn system<S: Store>(s: &mut S, vol: VolumeId) -> Vec<(FileName, u32)> {
    let mut got = Vec::new();
    match s.list(vol, Dir::System, &mut |f, n| got.push((f, n))) {
        Ok(()) | Err(StoreError::NotFound) => got,
        Err(e) => panic!("{e:?}"),
    }
}

#[test]
fn a_bank2_image_is_staged_whole() {
    let mut s = FatStore::new(fat16(16_384, 1));
    let vol = card(&mut s);
    let img = bank2_image(&body(4352), console::SEAL);
    assert_eq!(img.len(), 1 << 20);
    assert_eq!(
        ask(&mut s, &put_line(BANK2, &img), &lines(&img)),
        "READY\nOK\n"
    );
    assert_eq!(read(&mut s, vol, bank2_file()), Some(img.clone()));
    // Staged again, it replaces the old file.
    let new = bank2_image(&body(8192 - 256), console::SEAL);
    assert_eq!(
        ask(&mut s, &put_line(BANK2, &new), &lines(&new)),
        "READY\nOK\n"
    );
    assert_eq!(system(&mut s, vol), [(bank2_file(), 1 << 20)]);
    assert_eq!(read(&mut s, vol, bank2_file()), Some(new));
    clean(s.device());
}

/// One for another build is kept: the boot after its firmware installs it.
#[test]
fn a_stale_bank2_image_is_kept_and_says_whose() {
    let mut s = FatStore::new(fat16(16_384, 1));
    let vol = card(&mut s);
    let img = bank2_image(&body(4352), *b"OTHERONE");
    assert_eq!(
        ask(&mut s, &put_line(BANK2, &img), &lines(&img)),
        "READY\nOK staged: needs firmware 0.2.0 02e440e2\n"
    );
    assert_eq!(read(&mut s, vol, bank2_file()), Some(img));
    clean(s.device());
}

#[test]
fn a_file_that_is_not_a_bank2_image_is_refused_and_gone() {
    let mut s = FatStore::new(fat16(16_384, 1));
    let vol = card(&mut s);
    let mut torn = bank2_image(&body(4352), console::SEAL);
    torn[300] ^= 1;
    let mut uncommitted = bank2_image(&body(4352), console::SEAL);
    uncommitted[0xE0] = 0xFF;
    for bad in [vec![0u8; 1024], torn, uncommitted, vec![0xFF; 512]] {
        assert_eq!(
            ask(&mut s, &put_line(BANK2, &bad), &lines(&bad)),
            "READY\nERR put: not a bank-2 image\n"
        );
        assert_eq!(system(&mut s, vol), []);
    }
    clean(s.device());
}

#[test]
fn an_unsealed_unit_stages_nothing() {
    let mut s = FatStore::new(fat16(16_384, 1));
    let vol = card(&mut s);
    let img = bank2_image(&body(4352), console::SEAL);
    let mut unit = Fake::new(&mut s);
    unit.seal = None;
    let (said, _) = ask_unit(&mut unit, &put_line(BANK2, &img), &lines(&img), 0);
    assert_eq!(said, "ERR put: firmware unsealed\n");
    assert_eq!(system(&mut s, vol), []);
}

/// A bad transfer leaves no staged file, whatever was there.
#[test]
fn a_failed_bank2_transfer_leaves_nothing() {
    let mut s = FatStore::new(fat16(16_384, 1));
    let vol = card(&mut s);
    let img = bank2_image(&body(4352), console::SEAL);
    let line = format!("put {BANK2} {} {:08x}\n", img.len(), crc(&img) ^ 1);
    assert_eq!(
        ask(&mut s, &line, &lines(&img)),
        "READY\nERR put: CRC mismatch\n"
    );
    assert_eq!(system(&mut s, vol), []);
    clean(s.device());
}

/// `img` over a planted file's chain.
fn fill_chain(t: &tree::Tree, chain: &[u32], img: &[u8]) {
    let per = t.l.blocks_per_cluster();
    let blocks = chain
        .iter()
        .flat_map(|&c| (0..per).map(move |i| t.l.cluster_block(c).unwrap() + i));
    let mut d = t.disk.0.borrow_mut();
    for (b, part) in blocks.zip(img.chunks(512)) {
        d[(image::PART_LBA + b) as usize][..part.len()].copy_from_slice(part);
    }
}

/// `chimera-0.2.0.bk2` dropped in the root by a host, as its short name
/// `CHIMER~2.BK2` after a long-name run: the boot finds it, past one for
/// another build and the `.bin` beside it.
#[test]
fn the_boot_finds_a_bk2_dropped_in_the_root() {
    let disk = fat16(16_384, 1);
    let good = bank2_image(&body(4352), console::SEAL);
    let stale = bank2_image(&body(4352), *b"SEAL0002");
    {
        let mut t = tree::Tree::new(&disk);
        let mut root = t.root();
        for (short, long, img) in [
            (b"CHIMER~1BK2", "chimera-0.1.0.bk2", &stale),
            (b"CHIMER~2BK2", "chimera-0.2.0.bk2", &good),
        ] {
            let f = t.file(
                &mut root,
                *short,
                Some(long),
                (img.len() as u32, 0),
                1,
                None,
            );
            fill_chain(&t, &f.chain, img);
        }
        t.file(
            &mut root,
            *b"CHIMER~3BIN",
            Some("chimera-0.2.0.bin"),
            (900, 0),
            2,
            None,
        );
    }
    let mut s = FatStore::new(disk);
    let seal = chimera_image::Seal::new(console::SEAL).unwrap();
    let (img, h) = find_staged(&mut s, &chimera_image::Verdict::Empty, &seal).expect("found");
    assert_eq!(
        img.file(),
        FileName::new(Dir::Root, b"CHIMER~2", b"BK2").unwrap()
    );
    assert_eq!(h.version.as_str(), "0.2.0 02e440e2");
    let vol = s.mount().unwrap();
    let mut root = Vec::new();
    s.list(vol, Dir::Root, &mut |f, n| root.push((f, n)))
        .unwrap();
    assert_eq!(root.len(), 3, "{root:?}");
}
