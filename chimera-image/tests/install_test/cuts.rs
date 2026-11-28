// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// After the cut, a verdict of `Good` for `seal` means exactly `img`; and,
/// without leaning on the CRC, `img`'s header committed in flash means its
/// body is all there too.
fn good_means_exact(f: &mut SimFlash, img: &[u8], s: [u8; 8]) {
    if let Verdict::Good(_) = judge(f, &seal(s)) {
        assert_eq!(f.image(img.len()), img, "Good with wrong bytes");
    }
    if f.mem[..256] == img[..256] {
        assert_eq!(f.image(img.len()), img, "committed before the body");
    }
}

fn cut_loop(old: Option<&[u8]>) {
    let new = sealed(&sparse_3_sector(0x33), SEAL_B);
    let want = seal(SEAL_B);
    let base = || {
        let mut f = SimFlash::new();
        if let Some(o) = old {
            assert!(run(&mut f, o, &seal(SEAL_A)).is_ok());
            f.ops.clear();
        }
        f
    };
    let mut whole = base();
    assert!(run(&mut whole, &new, &want).is_ok());
    let total = whole.ops.len();
    assert!(matches!(whole.ops[2], Op::Erase(Bank2Sector::S2)));
    let mut opened = 0;
    for n in 0..=total {
        let mut f = base();
        f.rng = Rng(0x9E37_79B9 ^ n as u32);
        f.cut_after(n);
        let r = run(&mut f, &new, &want);
        assert_eq!(r.is_ok(), n == total, "cut {n}: {r:?}");
        f.reboot();
        good_means_exact(&mut f, &new, SEAL_B);
        if let Some(o) = old {
            good_means_exact(&mut f, o, SEAL_A);
        }
        if Door::open(&mut f, &want).is_ok() {
            opened += 1;
        }
        assert!(run(&mut f, &new, &want).is_ok(), "reinstall after cut {n}");
        assert!(Door::open(&mut f, &want).is_ok());
        assert_eq!(f.image(new.len()), &new[..]);
    }
    // Only the uncut install opens: the commit word is the last op.
    assert_eq!(opened, 1);
}

#[test]
fn power_cut_never_opens_wrong() {
    cut_loop(None);
}

#[test]
fn power_cut_over_another_image_never_opens_wrong() {
    let old = sealed(&dense(3 * SECTOR + 1024, 0xC3), SEAL_A);
    cut_loop(Some(&old));
}
