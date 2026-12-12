// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn install_opens() {
    let img = sealed(&dense(200 * 1024, 0x5A), SEAL_A);
    let mut f = SimFlash::new();
    assert_eq!(run(&mut f, &img, &seal(SEAL_A)), Ok(header(&img)));
    assert!(Door::open(&mut f, &seal(SEAL_A)).is_ok());
    assert_eq!(f.image(img.len()), &img[..]);
    assert!(f.mem[img.len()..].iter().all(|&b| b == 0xFF));
}

#[test]
fn erased_body_words_are_skipped() {
    let img = sealed(&sparse_3_sector(0), SEAL_A);
    let mut f = SimFlash::new();
    assert!(run(&mut f, &img, &seal(SEAL_A)).is_ok());
    let programs = f.ops.iter().filter(|o| matches!(o, Op::Program(_))).count();
    let live = img[256..]
        .chunks(32)
        .filter(|w| w.iter().any(|&b| b != 0xFF));
    assert_eq!(programs, live.count() + 8);
    assert_eq!(f.image(img.len()), &img[..]);
}

#[test]
fn stale_staged_touches_nothing() {
    let img = sealed(&dense(4096, 1), SEAL_B);
    let mut f = SimFlash::new();
    let r = run(&mut f, &img, &seal(SEAL_A));
    assert!(
        matches!(r, Err(InstallFail::Staged(Verdict::Stale { .. }))),
        "{r:?}"
    );
    assert!(f.ops.is_empty());
}

#[test]
fn bad_staged_touches_nothing() {
    let mut img = sealed(&dense(4096, 1), SEAL_A);
    img[300] ^= 1;
    let mut f = SimFlash::new();
    let r = run(&mut f, &img, &seal(SEAL_A));
    assert_eq!(r, Err(InstallFail::Staged(Verdict::Corrupt)));
    let r = run(&mut f, &[0xFF; 256], &seal(SEAL_A));
    assert_eq!(r, Err(InstallFail::Staged(Verdict::Empty)));
    assert!(f.ops.is_empty());
}

#[test]
fn staged_changed_under_the_writer_never_commits() {
    let img = sealed(&dense(8192, 3), SEAL_A);
    let mut f = SimFlash::new();
    let mut s = Staged::new(img.clone());
    // The copy's first read flips a byte the judge has passed.
    s.flip = Some((JUDGE_READS + 1, 256 + 1100));
    let r = install(
        &mut f,
        &mut s,
        &seal(SEAL_A),
        &mut [0u8; chimera_image::READ_LEN],
    );
    assert_eq!(r, Err(InstallFail::Readback(Verdict::Corrupt)));
    assert!(!f.ops.contains(&Op::Program(BANK2_BASE + COMMIT_OFF)));
    assert_eq!(judge(&mut f, &seal(SEAL_A)), Verdict::Empty);
}

#[test]
fn staged_failing_mid_copy_never_commits() {
    let img = sealed(&dense(8192, 3), SEAL_A);
    let mut f = SimFlash::new();
    let mut s = Staged::new(img);
    s.fail_from = Some(JUDGE_READS + 5);
    let r = install(
        &mut f,
        &mut s,
        &seal(SEAL_A),
        &mut [0u8; chimera_image::READ_LEN],
    );
    assert_eq!(r, Err(InstallFail::Io));
    assert_eq!(judge(&mut f, &seal(SEAL_A)), Verdict::Empty);
}

#[test]
fn commit_word_is_last_op() {
    let img = sealed(&dense(300 * 1024, 7), SEAL_A);
    let mut f = SimFlash::new();
    assert!(run(&mut f, &img, &seal(SEAL_A)).is_ok());
    use Bank2Sector::*;
    // Fresh slots read erased: marker, tag, code each, no erase.
    assert_eq!(f.ops[..4], [S0, S1, S2, S3].map(Op::Erase));
    let slot_words: Vec<Op> = Slot::ALL
        .into_iter()
        .flat_map(|s| [s.marker_addr(), s.tag_addr(), s.base()])
        .map(Op::Program)
        .collect();
    assert_eq!(f.ops[4..10], slot_words[..]);
    assert_eq!(f.ops.last(), Some(&Op::Program(0x0810_00E0)));
    let progs: Vec<u32> = f.ops[10..]
        .iter()
        .map(|o| match o {
            Op::Program(a) => *a,
            Op::Erase(_) => panic!("erase after a program"),
        })
        .collect();
    // Body upward from 0x100, then header words 0x00..0xDF, then the commit.
    let n = progs.len();
    assert!(progs[..n - 8].windows(2).all(|w| w[0] < w[1]));
    assert_eq!(progs[0], 0x0810_0100);
    let hdr: Vec<u32> = (0..7).map(|i| 0x0810_0000 + 32 * i).collect();
    assert_eq!(progs[n - 8..n - 1], hdr[..]);
}

#[test]
fn install_over_committed_flash_reinstalls() {
    let old = sealed(&dense(300 * 1024, 1), SEAL_A);
    let new = sealed(&dense(4096, 2), SEAL_B);
    let mut f = SimFlash::new();
    assert!(run(&mut f, &old, &seal(SEAL_A)).is_ok());
    assert!(run(&mut f, &new, &seal(SEAL_B)).is_ok());
    assert_eq!(f.image(new.len()), &new[..]);
    assert!(Door::open(&mut f, &seal(SEAL_A)).is_err());
}

#[test]
fn flash_errors_never_open() {
    let img = sealed(&dense(4096, 2), SEAL_A);
    let mut f = SimFlash::new();
    f.dead = true;
    let r = run(&mut f, &img, &seal(SEAL_A));
    assert_eq!(
        r,
        Err(InstallFail::Flash(
            FlashFail::Timeout,
            FlashAt::Sector(Bank2Sector::S0)
        ))
    );
    assert!(Door::open(&mut f, &seal(SEAL_A)).is_err());
}

/// A failed op names its sector or word: S1's erase, then the first body
/// word after the four erases and the six slot words.
#[test]
fn a_flash_failure_says_where() {
    let img = sealed(&dense(4096, 2), SEAL_A);
    let mut f = SimFlash::new();
    f.cut_after(1);
    let r = run(&mut f, &img, &seal(SEAL_A));
    let s1 = FlashAt::Sector(Bank2Sector::S1);
    assert_eq!(r, Err(InstallFail::Flash(FlashFail::Timeout, s1)));
    let mut f = SimFlash::new();
    f.cut_after(10);
    let r = run(&mut f, &img, &seal(SEAL_A));
    let at = Bank2Word::new(BANK2_BASE + HEADER_LEN).unwrap();
    assert_eq!(
        r,
        Err(InstallFail::Flash(FlashFail::Timeout, FlashAt::Word(at)))
    );
}
