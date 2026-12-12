// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! What a staged image's judge costs the card (private #533).

use super::*;
use chimera_core::console::{CardImage, STAGED};
use chimera_image::{READ_LEN, Seal, Verdict, judge};
use image::fat16_clusters_of;

/// Device reads one judge of a staged image takes, on a card of
/// `per`-block clusters.
fn judge_reads(per: u8) -> u32 {
    let disk = Rc::new(fat16_clusters_of(4_200, per, 1));
    let mut store = probed(&disk);
    let vol = store.mount().unwrap();
    store.make_dir(vol, Dir::Chimera).unwrap();
    store.make_dir(vol, Dir::System).unwrap();
    let img = bank2_image(&body(745_000), console::SEAL);
    store
        .write(vol, STAGED, &mut |sink| sink.put(&img))
        .unwrap();
    let seal = Seal::new(console::SEAL).unwrap();
    let before = log(&store).reads.get();
    let verdict = judge(&mut CardImage::new(&mut store, vol), &seal);
    assert!(matches!(verdict, Verdict::Good(_)), "{verdict:?}");
    log(&store).reads.get() - before
}

/// The file's look-up, paid once a pass: the volume's boot block, the
/// three directories' blocks on the way down and the FAT blocks linking
/// them, with room to spare.
const LOOKUP_READS: u32 = 24;

/// Each card block once, and per `READ_LEN` read only the volume's two
/// blocks and at most one FAT block: the look-up once, never the chain from
/// its start again. Was 42,030 reads on one-block clusters, 20,505 on eight
/// and 16,390 on 64 (512 B a read, each from the file's look-up).
#[test]
fn a_judge_reads_each_block_once_and_walks_no_chain() {
    let blocks = (1u32 << 20) / 512;
    // The header, then the body up to the next block, then `READ_LEN`s.
    let reads = 2 + (1 << 20) / READ_LEN as u32 - 1;
    for per in [1, 8, 64] {
        let taken = judge_reads(per);
        eprintln!("{per}-block clusters: {taken} reads a judge");
        assert!(
            taken <= blocks + 1 + 3 * reads + LOOKUP_READS,
            "{per}: {taken}"
        );
    }
    // 5,143 at 1 KiB a read; 512 B reads would take thousands more.
    let one_block = judge_reads(1);
    assert!(
        one_block < 5_200,
        "1-block clusters: {one_block} reads a judge"
    );
}

/// The self-update's check of a staged bank-1 image, 2 KiB a read from its
/// start: each block once, and the look-up once.
#[test]
fn a_bank1_check_reads_each_block_once() {
    use chimera_hal::store::BANK1_IMAGE;
    const LEN: usize = 908_216;
    use chimera_core::console::BANK1_CHECK_CHUNK as CHUNK;
    for per in [1u8, 8, 64] {
        let disk = Rc::new(fat16_clusters_of(4_200, per, 1));
        let mut store = probed(&disk);
        let vol = store.mount().unwrap();
        let bin = body(LEN);
        store
            .write(vol, BANK1_IMAGE, &mut |sink| sink.put(&bin))
            .unwrap();
        let before = log(&store).reads.get();
        let mut img = CardImage::at(&mut store, vol, BANK1_IMAGE);
        let mut buf = [0u8; CHUNK];
        for off in (0..LEN).step_by(CHUNK) {
            let len = CHUNK.min(LEN - off);
            chimera_image::ImageRead::read(&mut img, off as u32, &mut buf[..len]).unwrap();
            assert_eq!(buf[..len], bin[off..off + len]);
        }
        let taken = log(&store).reads.get() - before;
        eprintln!("{per}-block clusters: {taken} reads a bank-1 check");
        let (blocks, reads) = (LEN.div_ceil(512) as u32, LEN.div_ceil(CHUNK) as u32);
        assert!(taken <= blocks + 3 * reads + LOOKUP_READS, "{per}: {taken}");
    }
}
