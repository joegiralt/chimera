// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// `GET <len>`, its base64 lines, `CRC <hex>` and `OK`: the bytes and their CRC.
fn parse_get(said: &str) -> (Vec<u8>, u32) {
    let mut lines = said.lines();
    let len: usize = lines
        .next()
        .unwrap()
        .strip_prefix("GET ")
        .unwrap()
        .parse()
        .unwrap();
    let mut data = Vec::new();
    let mut crc_line = None;
    for l in lines.by_ref() {
        if let Some(c) = l.strip_prefix("CRC ") {
            crc_line = Some(u32::from_str_radix(c, 16).unwrap());
            break;
        }
        assert!(l.len() <= 64, "{l}");
        data.extend(unbase64(l));
    }
    assert_eq!(lines.next(), Some("OK"));
    assert_eq!(lines.next(), None);
    assert_eq!(data.len(), len);
    (data, crc_line.unwrap())
}

fn unbase64(l: &str) -> Vec<u8> {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let v = |c: u8| A.iter().position(|&a| a == c).map(|x| x as u32);
    let mut out = Vec::new();
    for q in l.as_bytes().chunks(4) {
        let n = q.iter().fold(0, |n, &c| n << 6 | v(c).unwrap_or(0));
        let k = q.iter().filter(|&&c| c != b'=').count() - 1;
        out.extend(&n.to_be_bytes()[1..1 + k]);
    }
    out
}

#[test]
fn get_streams_the_picked_side() {
    let mut s = FatStore::new(fat16(16_384, 1));
    library(&mut s);
    let (data, c) = parse_get(&ask(&mut s, "get /CHIMERA/SOUNDS/S0000001\n", b""));
    assert_eq!(data, on_card(&mut s, "S0000001.A").unwrap());
    assert_eq!(c, crc(&data));
    // The newer side of a pair; then, with it torn, the other.
    let (data, _) = parse_get(&ask(&mut s, "get /chimera/sounds/s0000002\n", b""));
    assert_eq!(data, on_card(&mut s, "S0000002.B").unwrap());
    let mut torn = data.clone();
    torn[40] ^= 1;
    overwrite(&mut s, "S0000002.B", &torn);
    let (data, _) = parse_get(&ask(&mut s, "get /CHIMERA/SOUNDS/S0000002\n", b""));
    assert_eq!(data, on_card(&mut s, "S0000002.A").unwrap());
}

#[test]
fn get_of_a_torn_pair_says_why() {
    let mut s = FatStore::new(fat16(16_384, 1));
    library(&mut s);
    overwrite(&mut s, "S0000002.A", b"");
    let mut b = on_card(&mut s, "S0000002.B").unwrap();
    b.truncate(b.len() - 10);
    overwrite(&mut s, "S0000002.B", &b);
    assert_eq!(
        ask(&mut s, "get /CHIMERA/SOUNDS/S0000002\n", b""),
        "ERR get: FILE IS CUT SHORT\n"
    );
    assert_eq!(
        ask(&mut s, "get /CHIMERA/SOUNDS/S0000003\n", b""),
        "ERR get: not found\n"
    );
}
