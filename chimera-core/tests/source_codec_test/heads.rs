// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn head_round_trips() {
    for (shape, count) in [
        (Shape::Plain, 1),
        (Shape::Transwave, 32),
        (Shape::ZoneSet, 24),
    ] {
        let h = SourceHead {
            sref: SourceRef {
                crc: 0xDEAD_BEEF,
                frames: 123_457,
                rate: 31_250,
            },
            shape,
            count,
            root: 0xBEEF,
            period_q16: 0x0123_4567,
            name: SoundName::new("CHOIR LOOP").unwrap(),
        };
        let b = h.to_bytes();
        assert_eq!(b.len(), 34);
        assert_eq!(SourceHead::from_bytes(&b), Some(h), "{shape:?}");
        assert_eq!(b[10], shape as u8);
        assert_eq!(b[11], count);
        assert_eq!(&b[12..14], &0xBEEFu16.to_le_bytes());
        assert_eq!(&b[14..18], &0x0123_4567u32.to_le_bytes());
        assert_eq!(&b[18..], &h.name.padded());
        assert_eq!(SourceHead::from_bytes(&b[..33]), None, "short");
        let mut bad = b;
        bad[10] = 3;
        assert_eq!(SourceHead::from_bytes(&bad), None, "an unknown shape");
    }
}

#[test]
fn crc_ignores_labels() {
    let (a, data) = source(1, 600, "A");
    let mut b = a;
    b.name = SoundName::new("ANOTHER").unwrap();
    b.root = 4_321;
    b.period_q16 = 99 << 16;
    // The labels aren't in what the CRC covers at all.
    assert_eq!(source_crc(WholeShape::Plain, b.count, &data), a.sref.crc);
    assert_ne!(
        source_crc(WholeShape::Transwave, 1, &data),
        a.sref.crc,
        "shape"
    );
    assert_ne!(source_crc(WholeShape::Plain, 2, &data), a.sref.crc, "count");
    let mut one = data.clone();
    one[300] ^= 1;
    assert_ne!(source_crc(WholeShape::Plain, 1, &one), a.sref.crc, "a byte");
    assert_eq!(source_file(a.sref).dir(), Dir::Tapes);
    assert_eq!(
        source_file(a.sref).stem(),
        format!("{:08X}", a.sref.crc).as_bytes()
    );
    assert_eq!(source_file(a.sref).ext(), b"SRC");
}

#[test]
fn pool_source_round_trips() {
    let (mut p, _) = Project::boxed();
    for (crc, frames) in [(0x0300, 900), (0x0100, 64), (0x0200, 2_001)] {
        p.source_store(sref(crc, frames), &[crc as u8; 40]).unwrap();
    }
    let bytes = encode_project(&p);
    let refs = pool_sources(&bytes);
    // In slot order, after `Fx` and its blocks, before the first `Slot`.
    let want: Vec<Vec<u8>> = [(0x0300, 900), (0x0100, 64), (0x0200, 2_001)]
        .map(|(c, f)| sref(c, f).to_bytes().to_vec())
        .into();
    assert_eq!(refs, want);
    let tags: Vec<ReadTag> = records(&bytes).into_iter().map(|(t, _)| t).collect();
    let at = |t: RecordTag| tags.iter().position(|&x| x == ReadTag::Known(t)).unwrap();
    let (fx, first, slot) = (
        at(RecordTag::Fx),
        at(RecordTag::PoolSource),
        at(RecordTag::Slot),
    );
    assert!(fx < first && first + 3 <= slot);
    assert!(
        tags[fx + 1..first]
            .iter()
            .all(|&t| t == ReadTag::Known(RecordTag::Block))
    );
    assert!(
        records(&bytes)
            .iter()
            .all(|(t, _)| *t != ReadTag::Known(RecordTag::SourceData)),
        "no audio in a project"
    );
    let (mut q, _) = Project::boxed();
    decode_project(&bytes, &mut q).unwrap();
    assert_eq!(encode_project(&q), bytes, "byte-equal");
    // No card read here: each ref is an absent entry, costing nothing.
    for (slot, (c, f)) in [(0x0300, 900), (0x0100, 64), (0x0200, 2_001)]
        .into_iter()
        .enumerate()
    {
        let id = q.pool().find_source(sref(c, f)).expect("the ref");
        assert_eq!(id.index(), slot, "the same slot");
        assert!(q.pool().source(id).unwrap().absent());
    }
    assert_eq!(q.pool().source_used(), Cost::default());
}

/// `[Plain, 1]` and 96 zero bytes; zlib's CRC-32 agrees.
const PLAIN_ZEROS: u32 = 0x3930_09AA;

/// `[Transwave, 2]` and the bytes 0..96; zlib's CRC-32 agrees.
const TRANSWAVE_RAMP: u32 = 0x2617_6512;

/// The stems are an on-card contract: a `Plain` and a `Transwave` CRC,
/// pinned. A change to the prefix, its order, or the hash renames every
/// `.SRC` on every card.
#[test]
fn source_crcs_are_pinned() {
    let ramp: Vec<u8> = (0..96u8).collect();
    assert_eq!(source_crc(WholeShape::Plain, 1, &[0; 96]), PLAIN_ZEROS);
    assert_eq!(source_crc(WholeShape::Transwave, 2, &ramp), TRANSWAVE_RAMP);
}
