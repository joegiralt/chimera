// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[derive(Clone, Copy)]
enum K {
    E4,
    E5,
    Tag,
    Code,
    Marker,
}

fn slot_seq(s: Slot, ks: &[K]) -> Vec<PlanOp> {
    let (s4, s5) = s.sectors();
    let [code, tag, marker] =
        own_words(s).map(|(a, w)| PlanOp::Program(Bank2Word::new(a).unwrap(), w));
    ks.iter()
        .map(|k| match k {
            K::E4 => PlanOp::Erase(s4),
            K::E5 => PlanOp::Erase(s5),
            K::Tag => tag,
            K::Code => code,
            K::Marker => marker,
        })
        .collect()
}

/// The slots' part of the plan for `f`'s evidence.
fn slot_part(f: &mut SimFlash, ours: SlotSet) -> (SlotPlan, Vec<PlanOp>) {
    let p = guard(f, ours).unwrap();
    let ops = plan(&header(&img(SEAL_B)), &p).ops()[4..].to_vec();
    (p, ops)
}

fn both(ks: &[K]) -> Vec<PlanOp> {
    let mut v = slot_seq(Slot::Mixer, ks);
    v.extend(slot_seq(Slot::Edit, ks));
    v
}

/// Flags the word at `addr` as failing ECC.
fn flag(f: &mut SimFlash, addr: u32) {
    f.bad[((addr - BANK2_BASE) / 32) as usize] = true;
}

#[test]
fn plan_orders_the_slots() {
    use K::*;
    let (p, ops) = slot_part(&mut installed(SEAL_A), SlotSet::NONE);
    for s in Slot::ALL {
        assert_eq!(p.evidence(s), Evidence::Tag);
    }
    assert_eq!(ops, both(&[E5, Marker, E4, Tag, Code]));
}

/// Both sectors erased: marker, tag, code and no erase. An erased sector is
/// never erased again.
#[test]
fn plan_skips_an_erased_end_sector() {
    use K::*;
    let (p, ops) = slot_part(&mut SimFlash::new(), SlotSet::NONE);
    let erased = Evidence::Scan {
        s4_erased: true,
        s5_erased: true,
    };
    for s in Slot::ALL {
        assert_eq!(p.evidence(s), erased);
    }
    assert_eq!(ops, both(&[Marker, Tag, Code]));
}

#[test]
fn plan_goes_s4_first_after_a_marker() {
    use K::*;
    let mut f = installed(SEAL_A);
    f.erase(Bank2Sector::S4).unwrap();
    f.erase(Bank2Sector::S6).unwrap();
    let (p, ops) = slot_part(&mut f, SlotSet::NONE);
    for s in Slot::ALL {
        assert_eq!(p.evidence(s), Evidence::Marker);
    }
    let s4_first = both(&[E4, Tag, Code, E5, Marker]);
    assert_eq!(ops, s4_first);
    // The boot's slot mark, unread: the same.
    let (p, ops) = slot_part(&mut SimFlash::new(), SlotSet::ALL);
    for s in Slot::ALL {
        assert_eq!(p.evidence(s), Evidence::Mark);
    }
    assert_eq!(ops, s4_first);
    // A scan with neither sector erased: the same.
    let mut f = SimFlash::new();
    for s in Slot::ALL {
        flag(&mut f, s.tag_addr());
        flag(&mut f, s.marker_addr());
    }
    let (p, ops) = slot_part(&mut f, SlotSet::NONE);
    let neither = Evidence::Scan {
        s4_erased: false,
        s5_erased: false,
    };
    for s in Slot::ALL {
        assert_eq!(p.evidence(s), neither);
    }
    assert_eq!(ops, s4_first);
}

#[test]
fn plan_writes_the_tag_first_onto_an_erased_s4() {
    use K::*;
    let mut f = SimFlash::new();
    for s in Slot::ALL {
        flag(&mut f, s.marker_addr());
    }
    let (p, ops) = slot_part(&mut f, SlotSet::NONE);
    let s4_erased = Evidence::Scan {
        s4_erased: true,
        s5_erased: false,
    };
    for s in Slot::ALL {
        assert_eq!(p.evidence(s), s4_erased);
    }
    assert_eq!(ops, both(&[Tag, Code, E5, Marker]));
}

#[test]
fn plan_writes_the_marker_first_into_an_erased_s5() {
    use K::*;
    let mut f = SimFlash::new();
    for s in Slot::ALL {
        flag(&mut f, s.tag_addr());
    }
    let (p, ops) = slot_part(&mut f, SlotSet::NONE);
    let s5_erased = Evidence::Scan {
        s4_erased: false,
        s5_erased: true,
    };
    for s in Slot::ALL {
        assert_eq!(p.evidence(s), s5_erased);
    }
    assert_eq!(ops, both(&[Marker, E4, Tag, Code]));
}

/// SimFlash panics on a second program; each slot word is programmed once,
/// by the plan, on a first install and over an installed unit.
#[test]
fn the_body_never_reprograms_a_slot_word() {
    let b = img(SEAL_B);
    for mut f in [SimFlash::new(), installed(SEAL_A)] {
        assert!(guarded(&mut f, &b, SEAL_B).unwrap().is_ok());
        for (a, _) in Slot::ALL.into_iter().flat_map(own_words) {
            let n = f.ops.iter().filter(|o| **o == Op::Program(a)).count();
            assert_eq!(n, 1, "{a:#x}");
        }
        assert_eq!(f.image(b.len()), &b[..]);
    }
}

#[test]
fn a_reinstall_with_slots_already_ours_ends_open() {
    let b = img(SEAL_B);
    let mut f = installed(SEAL_A);
    let p = guard(&mut f, SlotSet::ALL).unwrap();
    let r = install_with(
        &mut f,
        &mut Img(&b),
        &seal(SEAL_B),
        &mut [0u8; chimera_image::READ_LEN],
        &mut (),
        &p,
    );
    assert!(r.is_ok(), "{r:?}");
    assert!(Door::open(&mut f, &seal(SEAL_B)).is_ok());
    for s in Slot::ALL {
        assert_eq!(
            guard(&mut f, SlotSet::NONE).unwrap().evidence(s),
            Evidence::Tag
        );
    }
}

#[test]
fn every_tear_leaves_both_slots_ours() {
    let b = img(SEAL_B);
    let starts = [SimFlash::new(), installed(SEAL_A)];
    for tear in TEARS {
        for start in &starts {
            for n in 0..ops_in_full_install(start, &b) {
                let mut f = start.clone();
                f.tear = tear;
                cut(&mut f, n, &b, 0x9E37_79B9 ^ n as u32);
                assert!(guard(&mut f, SlotSet::NONE).is_ok(), "cut {n} {tear:?}");
                ends_open(&mut f, &b, &format!("cut {n} {tear:?}"));
            }
        }
    }
}

/// Gate 6 pull 3 (2026-11-16): over an installed unit, each slot's entry
/// erase cut after its marker, the sector left 0x00 with ECC valid. The
/// clean marker keeps the slot ours, the next install still erases the
/// entry sector before its tag and code, and it ends open.
#[test]
fn a_zeroed_entry_sector_after_the_marker_ends_open() {
    use K::*;
    let b = img(SEAL_B);
    let start = installed(SEAL_A);
    let ops = full_install_ops(&start, &b);
    for s in Slot::ALL {
        let entry = Op::Erase(s.sectors().0);
        let n = ops.iter().position(|&o| o == entry).unwrap();
        let mut f = start.clone();
        f.tear = Tear::Z;
        cut(&mut f, n, &b, 0x243F_6A88);
        let at = (s.base() - BANK2_BASE) as usize;
        assert!(f.mem[at..at + SECTOR].iter().all(|&x| x == 0), "{s:?}");
        let (p, plan) = slot_part(&mut f, SlotSet::NONE);
        assert_eq!(p.evidence(s), Evidence::Marker, "{s:?}");
        let mine = slot_seq(s, &[E4, Tag, Code, E5, Marker]);
        assert!(plan.windows(5).any(|w| w == mine), "{s:?}: {plan:?}");
        ends_open(&mut f, &b, &format!("{s:?} zeroed"));
    }
}

/// One cut from a clean tag or marker leaves a clean tag or marker: never
/// a scan, so a second cut still has evidence to keep.
#[test]
fn a_cut_from_a_tag_or_marker_keeps_one() {
    let b = img(SEAL_B);
    let tag = installed(SEAL_A);
    let mut marker = tag.clone();
    marker.erase(Bank2Sector::S4).unwrap();
    marker.erase(Bank2Sector::S6).unwrap();
    for tear in TEARS {
        for start in [&tag, &marker] {
            for n in 0..ops_in_full_install(start, &b) {
                let mut f = start.clone();
                f.tear = tear;
                cut(&mut f, n, &b, 0x6A09_E667 ^ n as u32);
                let p = guard(&mut f, SlotSet::NONE).unwrap();
                for s in Slot::ALL {
                    let e = p.evidence(s);
                    assert!(
                        matches!(e, Evidence::Tag | Evidence::Marker),
                        "cut {n} {tear:?} {s:?}: {e:?}"
                    );
                }
            }
        }
    }
}
