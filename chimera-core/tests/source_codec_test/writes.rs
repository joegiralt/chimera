// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A file the framer passes, whose samples stop short of its frames or
/// aren't the bytes its CRC names, reads as missing.
#[test]
fn a_framed_but_wrong_source_reads_missing() {
    let (h, data) = source(5, 1_000, "WRONG");
    let mut flipped = data.clone();
    flipped[10] ^= 1;
    // Short, under a CRC its own bytes match: only the length tells.
    let cut = &data[..data.len() - 3];
    let short = SourceHead {
        sref: SourceRef {
            crc: source_crc(WholeShape::Plain, 1, cut),
            ..h.sref
        },
        ..h
    };
    for (what, head, body) in [("short", short, cut), ("other bytes", h, &flipped[..])] {
        let mut s = MemStore::new(1);
        put_raw(&mut s, &head, body);
        let mut out = vec![0; DESC_LEN + data.len()];
        let r = Card::new()
            .run(&mut s, |s, r| read_source_into(s, r, head.sref, &mut out))
            .unwrap()
            .result;
        assert_eq!(r, Err(LoadError::File(FileError::Corrupt).into()), "{what}");
    }
    let mut s = MemStore::new(1);
    put_raw(&mut s, &h, &data);
    let mut out = vec![0; DESC_LEN + data.len()];
    let r = Card::new()
        .run(&mut s, |s, r| read_source_into(s, r, h.sref, &mut out))
        .unwrap()
        .result;
    assert_eq!(r, Ok(out.len()), "the same file whole");
}

/// A head and data TAPE couldn't play, or that disagree, are refused
/// before anything is written.
#[test]
fn write_source_refuses_what_tape_cant_play() {
    let (h, data) = source(6, 1_000, "BAD");
    let bad_crc = SourceHead {
        sref: SourceRef {
            crc: h.sref.crc ^ 1,
            ..h.sref
        },
        ..h
    };
    let (short, short_data) = source(6, 62, "SHORT");
    let slow = SourceHead {
        sref: SourceRef {
            rate: 3_999,
            ..h.sref
        },
        ..h
    };
    let two = SourceHead {
        count: 2,
        sref: SourceRef {
            crc: source_crc(WholeShape::Plain, 2, &data),
            ..h.sref
        },
        ..h
    };
    let zones = zone_set(&h, &data);
    let cases: [(&str, SourceHead, &[u8]); 6] = [
        ("crc", bad_crc, &data),
        ("62 frames", short, &short_data),
        ("rate", slow, &data),
        ("a Plain of 2", two, &data),
        ("length", h, &data[..data.len() - 3]),
        ("a ZoneSet head alone, no zones", zones, &data),
    ];
    for (what, head, d) in cases {
        let mut s = MemStore::new(1);
        let r = Card::new()
            .run(&mut s, |s, r| write_source(s, r, &head, d))
            .unwrap()
            .result;
        assert_eq!(r, Err(SaveError::File(FileError::Bounds)), "{what}");
        let vol = s.mount().unwrap();
        let none = s.list(vol, Dir::Chimera, &mut |_, _| {});
        assert_eq!(none, Err(StoreError::NotFound), "{what}: nothing written");
    }
}

/// A write that doesn't read back whole is never sealed: the next write
/// replaces it.
#[test]
fn write_source_verifies_before_sealing() {
    let (h, data) = source(7, 1_000, "GARBLE");
    let mut s = odd();
    s.hook.garble = true;
    let r = Card::new()
        .run(&mut s, |s, r| write_source(s, r, &h, &data))
        .unwrap()
        .result;
    assert_eq!(r, Err(SaveError::File(FileError::BadCrc)));
    s.hook.garble = false;
    let r = Card::new()
        .run(&mut s, |s, r| write_source(s, r, &h, &data))
        .unwrap()
        .result;
    assert_eq!(r, Ok(Wrote::Replaced), "unsealed, so replaced");
}

/// A source file is exactly `source_file_min_len` long as `write_source`
/// writes it, whatever its last record holds.
#[test]
fn a_written_source_is_its_min_len() {
    for frames in [64, 336, 337, 1_001, 20_000] {
        let (head, data) = source(35, frames, "LEN");
        let mut store = MemStore::new(1);
        put_source(&mut store, &head, &data);
        let vol = store.mount().unwrap();
        let mut sizes = Vec::new();
        store
            .list(vol, Dir::Tapes, &mut |_, size| sizes.push(size))
            .unwrap();
        assert_eq!(sizes, [source_file_min_len(head.sref).unwrap()], "{frames}");
    }
}
