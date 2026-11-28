// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn plan_spans_s0_first() {
    use Bank2Sector::*;
    let h = |n: u32| Header {
        body_len: n,
        ..header(&sealed(&dense(32, 0), SEAL_A))
    };
    let p = slot_plan(&mut SimFlash::new());
    assert_eq!(low_erases(&plan(&h(100 * 1024), &p)), [S0]);
    assert_eq!(low_erases(&plan(&h(128 * 1024 - 256), &p)), [S0]);
    assert_eq!(low_erases(&plan(&h(128 * 1024 - 224), &p)), [S0, S1]);
    assert_eq!(low_erases(&plan(&h(200 * 1024), &p)), [S0, S1]);
    let low = [S0, S1, S2, S3];
    assert_eq!(low_erases(&plan(&h(512 * 1024 - 256), &p)), low);
    assert_eq!(low_erases(&plan(&h(IMAGE_BODY), &p)), low);
    // A header never parsed is clamped to the bank.
    assert_eq!(low_erases(&plan(&h(u32::MAX), &p)), low);
    assert_eq!(plan(&h(IMAGE_BODY), &p).ops()[..4], low.map(PlanOp::Erase));
}

#[test]
fn sectors_are_bank_2() {
    use Bank2Sector::*;
    let all = [S0, S1, S2, S3, S4, S5, S6, S7];
    for (i, s) in all.iter().enumerate() {
        assert_eq!(s.addr(), 0x0810_0000 + i as u32 * 0x2_0000, "{s:?}");
        assert_eq!(s.index(), i as u8);
    }
}

#[test]
fn bank2_word_refuses_outside() {
    for a in [
        0x0820_0000,
        0x080F_FFE0,
        0x0810_0010,
        0,
        0x0800_0000,
        u32::MAX,
    ] {
        assert!(Bank2Word::new(a).is_none(), "{a:#x}");
    }
    for a in [
        0x0810_0000,
        0x0817_FFE0,
        0x0818_0000,
        0x081F_FFE0,
        0x0812_0020,
    ] {
        assert_eq!(Bank2Word::new(a).map(|w| w.get()), Some(a));
    }
}
