// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Refusals before READY: nothing read, nothing written.
#[test]
fn refusals_before_ready_write_nothing() {
    let mut s = FatStore::new(fat16(16_384, 1));
    old_pair(&mut s);
    let before = s.device().0.borrow().clone();
    for line in [
        format!("put {PATH} {} 0\n", PUT_MAX_BYTES + 1),
        format!("put {PATH} 31 0\n"),
    ] {
        assert!(ask(&mut s, &line, b"").starts_with("ERR put: "), "{line}");
    }
    let usage = "ERR put takes /CHIMERA/PROJECTS/P#######.A, /CHIMERA/SOUNDS/S#######.A [--over], \
                 /CHIMERA/TAPES/<CRC>.SRC, /CHIMERA/BENCH/BEDS.CHK, /CHIMERA/TUNINGS/<stem>.SCL|KBM, \
                 /CHIMERA/MAPS/<stem>.A, \
                 or /CHIMERA/SYSTEM/BANK2.BK2, its size and CRC-32 in hex\n";
    for path in [
        "/CHIMERA/PROJECTS/AVRIL14.A",
        "/CHIMERA/PROJECTS/../SYSTEM.A",
        "/CHIMERA/PROJECTS//P0000014.A",
        "/CHIMERA/PROJECTS/",
        "/CHIMERA/SOUNDS/S0000001",
        "/CHIMERA/SOUNDS/../SYSTEM.A",
        "/CHIMERA/SOUNDS//S0000001.A",
        "/CHIMERA/SYSTEM.A",
        "/CHIMERA/BENCH/CARD0.BIN",
        "/CHIMERA/SYSTEM/BANK2.BIN",
        "/CHIMERA/SYSTEM/BANK2.BK",
        "PROJECTS/P0000014.A",
    ] {
        assert_eq!(
            ask(&mut s, &format!("put {path} 1 0\n"), b"QQ==\n"),
            usage,
            "{path}"
        );
    }
    assert!(
        s.device().0.borrow().clone() == before,
        "not a block written"
    );
}

/// A refused put to an id the card doesn't hold leaves no project to list:
/// the side it wrote goes with it.
#[test]
fn a_refused_put_to_a_new_id_lists_nothing() {
    let mut s = FatStore::new(fat16(16_384, 1));
    card(&mut s);
    let body = big_project_bytes("AVRIL 14", 1);
    let line = format!("put {PATH} {} {:08x}\n", body.len(), crc(&body) ^ 1);
    let (said, _) = ask_on(&mut s, &line, &lines(&body), 0);
    assert_eq!(said, "READY\nERR put: CRC mismatch\n");
    let mut listed = Vec::new();
    let _ = list_projects(&mut Card::new(), &mut s, &mut |e| listed.push(e.id));
    assert_eq!(listed, []);
    assert_eq!(ask(&mut s, "ls\n", b""), "OK\n");
    clean(s.device());
}

#[test]
fn the_open_project_is_refused() {
    let mut s = FatStore::new(fat16(16_384, 1));
    old_pair(&mut s);
    let body = project_bytes("AVRIL 14", 1);
    let arg = PutArg {
        to: PutTo::Project(ProjectId::new(ID).unwrap()),
        size: body.len() as u32,
        crc: crc(&body),
        resume: false,
    };
    let mut host = Host::new(&lines(&body), 0);
    put(arg, ProjectId::new(ID), None, &mut s, &mut host).unwrap();
    assert_eq!(
        String::from_utf8(host.out).unwrap(),
        "ERR put: project is open\n"
    );
    assert_eq!(loads(&mut s), Some(("OLD".into(), Generation::new(6))));
}

#[test]
fn a_sound_or_a_wrong_header_is_refused_before_a_write() {
    let mut s = FatStore::new(fat16(16_384, 1));
    old_pair(&mut s);
    let mut body = project_bytes("AVRIL 14", 1);
    body[6] = FileKind::Sound as u8;
    let (said, _) = ask_on(&mut s, &put_line(PATH, &body), &lines(&body), 0);
    assert_eq!(said, "READY\nERR put: WRONG FILE TYPE\n");
    body[6] = FileKind::Project as u8;
    body[4] = 2;
    let (said, _) = ask_on(&mut s, &put_line(PATH, &body), &lines(&body), 0);
    assert_eq!(said, "READY\nERR put: NEEDS NEWER FIRMWARE\n");
    assert_eq!(loads(&mut s), Some(("OLD".into(), Generation::new(6))));
    clean(s.device());
}

#[test]
fn a_read_only_side_is_refused() {
    let mut s = FatStore::new(fat16(16_384, 1));
    old_pair(&mut s);
    // A is the side a save writes: mark it read-only.
    let r = fat_check(s.device());
    let a = r.entry(b"P0000014A  ").unwrap().clone();
    let at = s
        .device()
        .block(a.block)
        .chunks(32)
        .position(|c| c == a.raw)
        .unwrap();
    s.device().0.borrow_mut()[a.block as usize][at * 32 + 11] |= 0x01;
    let body = project_bytes("AVRIL 14", 1);
    let (said, _) = ask_on(&mut s, &put_line(PATH, &body), &lines(&body), 0);
    assert_eq!(said, "READY\nERR put: FILE IS READ-ONLY\n");
    assert_eq!(loads(&mut s), Some(("OLD".into(), Generation::new(6))));
}

#[test]
fn a_full_card_fails_with_the_old_pair_whole() {
    // FAT16's fewest clusters, the old pair on it, then filled but 20 KB.
    let mut s = FatStore::new(with_clusters(4_085, 1));
    let vol = old_pair(&mut s);
    let free = s.free_bytes(vol).unwrap() as usize;
    let filler = FileName::new(Dir::Chimera, b"FILL", b"BIN").unwrap();
    s.write(vol, filler, &mut |w| w.put(&vec![0; free - 20_000]))
        .unwrap();
    let body = big_project_bytes("AVRIL 14", 1);
    assert!(body.len() > 20_000);
    let (said, unread) = ask_on(&mut s, &put_line(PATH, &body), &lines(&body), 0);
    assert_eq!(said, "READY\nERR put: CARD FULL\n");
    assert_eq!(unread, 0);
    assert_eq!(loads(&mut s), Some(("OLD".into(), Generation::new(6))));
    clean(s.device());
}

#[test]
fn ls_lists_projects_and_their_sizes() {
    let mut s = FatStore::new(fat16(16_384, 1));
    let vol = card(&mut s);
    assert_eq!(ask(&mut s, "ls\n", b""), "ERR ls: FILE NOT FOUND\n");
    s.make_dir(vol, Dir::Projects).unwrap();
    for (stem, n) in [(&b"P0000001"[..], 10), (b"P0000002", 2_000)] {
        let f = FileName::new(Dir::Projects, stem, b"A").unwrap();
        s.write(vol, f, &mut |w| w.put(&vec![0; n])).unwrap();
    }
    let f = FileName::new(Dir::Projects, b"README", b"").unwrap();
    s.write(vol, f, &mut |w| w.put(b"hi")).unwrap();
    assert_eq!(
        ask(&mut s, "ls\n", b""),
        "P0000001.A 10\nP0000002.A 2000\nREADME 2\nOK\n"
    );
    assert!(ask(&mut s, "ls /CHIMERA\n", b"").starts_with("ERR ls takes"));
}
