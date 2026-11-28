// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn a_put_onto_an_empty_card_loads() {
    let mut s = FatStore::new(fat16(16_384, 1));
    let vol = card(&mut s);
    let body = project_bytes("AVRIL 14", 9);
    assert_eq!(
        ask(&mut s, &put_line(PATH, &body), &lines(&body)),
        "READY\nOK\n"
    );
    // The unit's generation, not the file's: the first save.
    assert_eq!(loads(&mut s), Some(("AVRIL 14".into(), Generation::FIRST)));
    let a = read(&mut s, vol, side(Side::A)).unwrap();
    assert_eq!(a.len(), body.len());
    assert_eq!(
        a[28..a.len() - 4],
        body[28..body.len() - 4],
        "the records as sent"
    );
    assert_eq!(read(&mut s, vol, side(Side::B)), None);
    clean(s.device());
    assert_eq!(
        ask(&mut s, "ls\n", b""),
        format!("P0000014.A {}\nOK\n", body.len())
    );
}

/// An older generation in the file is renumbered past the pair: it is what
/// loads, never hidden behind its sibling, and the kept side is untouched.
#[test]
fn a_put_lands_on_the_unkept_side_as_the_newest() {
    let mut s = FatStore::new(fat16(16_384, 1));
    let vol = old_pair(&mut s);
    let kept = read(&mut s, vol, side(Side::B)).unwrap();
    let body = project_bytes("AVRIL 14", 1);
    assert_eq!(
        ask(
            &mut s,
            &put_line("/chimera/projects/p0000014.b", &body),
            &lines(&body)
        ),
        "READY\nOK\n"
    );
    assert_eq!(loads(&mut s), Some(("AVRIL 14".into(), Generation::new(7))));
    assert_eq!(
        read(&mut s, vol, side(Side::B)).unwrap(),
        kept,
        "B untouched"
    );
    let a = read(&mut s, vol, side(Side::A)).unwrap();
    let h = peek_header(a[..28].try_into().unwrap()).unwrap();
    assert_eq!(h.generation, Generation::new(7));
    clean(s.device());
}

/// Each failure after READY: its `ERR`, the old pair loading as it did,
/// the kept side untouched, nothing lost, and the host's data all read.
fn fails_after_ready(line: String, data: &[u8], per_byte_us: u64, err: &str) {
    fails_draining(line, data, per_byte_us, err, true)
}

/// As `fails_after_ready`; a slow host isn't drained within `DRAIN_MS`.
fn fails_draining(line: String, data: &[u8], per_byte_us: u64, err: &str, drained: bool) {
    let mut s = FatStore::new(fat16(16_384, 1));
    let vol = old_pair(&mut s);
    let kept = read(&mut s, vol, side(Side::B)).unwrap();
    let (said, unread) = ask_on(&mut s, &line, data, per_byte_us);
    assert_eq!(said, format!("READY\nERR put: {err}\n"));
    if drained {
        assert_eq!(unread, 0, "drained");
    }
    assert_eq!(loads(&mut s), Some(("OLD".into(), Generation::new(6))));
    assert_eq!(read(&mut s, vol, side(Side::B)).unwrap(), kept);
    clean(s.device());
}

#[test]
fn a_bad_crc_is_refused() {
    let body = project_bytes("AVRIL 14", 1);
    let line = format!("put {PATH} {} {:08x}\n", body.len(), crc(&body) ^ 1);
    fails_after_ready(line, &lines(&body), 0, "CRC mismatch");
}

#[test]
fn a_file_whose_own_crc_fails_is_refused() {
    let mut body = project_bytes("AVRIL 14", 1);
    let n = body.len();
    body[n - 1] ^= 1;
    fails_after_ready(
        put_line(PATH, &body),
        &lines(&body),
        0,
        "FILE CHECKSUM FAILED",
    );
}

#[test]
fn a_file_the_project_check_refuses_never_shadows_the_old() {
    // An unknown must-understand record: a load would refuse the side as
    // needing newer firmware. It never gets its trailer.
    let body = project_bytes("AVRIL 14", 1);
    let mut odd = body[..body.len() - 4].to_vec();
    odd.extend_from_slice(&[0x77, 0xF7, 0, 0]);
    let c = crc(&odd).to_le_bytes();
    odd.extend_from_slice(&c);
    fails_after_ready(
        put_line(PATH, &odd),
        &lines(&odd),
        0,
        "NEEDS NEWER FIRMWARE",
    );
}

#[test]
fn a_short_transfer_stalls() {
    let body = project_bytes("AVRIL 14", 1);
    let half = lines(&body[..body.len() / 2 / 48 * 48]);
    fails_after_ready(put_line(PATH, &body), &half, 0, "no block for 500 ms");
}

#[test]
fn a_host_under_a_block_in_500_ms_stalls() {
    // 1 ms a byte: a block's 690 line bytes take 690 ms.
    let body = project_bytes("AVRIL 14", 1);
    fails_draining(
        put_line(PATH, &body),
        &lines(&body),
        1_000,
        "no block for 500 ms",
        false,
    );
}

#[test]
fn an_abort_mid_way_stops_it() {
    let body = project_bytes("AVRIL 14", 1);
    let mut data = lines(&body[..2_400]);
    data.extend_from_slice(b"abort\n");
    data.extend_from_slice(&lines(&body[2_400..]));
    fails_after_ready(put_line(PATH, &body), &data, 0, "aborted");
}

#[test]
fn more_data_than_the_size_is_refused() {
    // Cut the fewest bytes (at least one) that leave the last line carrying
    // more than one, whatever the project's length.
    let full = project_bytes("AVRIL 14", 1);
    let cut = (1..).find(|c| (full.len() - c) % 48 > 1).unwrap();
    let body = &full[..full.len() - cut];
    assert!(
        body.len() % 48 > 1,
        "the last line carries more than one byte"
    );
    // Declared a byte short of what the last line carries.
    let line = format!("put {PATH} {} 0\n", body.len() - 1);
    fails_after_ready(line, &lines(body), 0, "more data than its size");
}

#[test]
fn bad_lines_are_refused() {
    let body = project_bytes("AVRIL 14", 1);
    let start = lines(&body[..96]);
    for bad in [
        &b"not base64!\n"[..],
        b"QUJD=QUJD\n",
        b"QUJ\n",
        &[b'A'; 68],
        b"QQ==QUJD\n",
        // Padding that ends a line but not the file.
        b"QQ==\n",
    ] {
        let data = [&start[..], bad].concat();
        fails_after_ready(put_line(PATH, &body), &data, 0, "bad data line");
    }
}

#[test]
fn a_put_past_the_deadline_times_out() {
    // 0.6 ms a byte: each block in time, the whole file past the deadline.
    // The deadline fires mid-data, so the bytes past a project's needn't be
    // one: as many copies as it takes.
    let one = big_project_bytes("AVRIL 14", 1);
    let body = one.repeat(3);
    assert!(
        lines(&body).len() as u64 * 600 > u64::from(PUT_DEADLINE_MS) * 1_000,
        "{} B",
        body.len()
    );
    fails_draining(put_line(PATH, &body), &lines(&body), 600, "timeout", false);
}
