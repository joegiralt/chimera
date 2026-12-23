// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Every block an address can name, in the tokens fixture's order: the
/// box's blocks (`PART`, the active Part's, a reserved token since
/// protocol 3 and never reachable), the kit, each pad's, then protocol
/// 4's: each Part's mix and sends, `RANDOM` and `TEMPO`.
fn all_blocks() -> Vec<Option<EdBlock>> {
    let prism = |b: &BlockRef| matches!(b, BlockRef::PrismTone(_) | BlockRef::PrismMod(_));
    let mut v: Vec<Option<EdBlock>> = BlockRef::ALL
        .into_iter()
        .filter(|b| !prism(b))
        .map(named)
        .collect();
    v.push(Some(EdBlock::Sound(
        SoundBlock::new(BlockRef::Kit).unwrap(),
    )));
    for p in PadId::ALL {
        v.extend(PadBlock::ALL.map(|b| Some(EdBlock::Pad(p, b))));
    }
    for p in PartId::ALL {
        v.extend(PartBlock::ALL.map(|b| Some(EdBlock::Part(p, b))));
    }
    v.push(named(BlockRef::Random));
    v.push(named(BlockRef::Tempo));
    // PRISM's blocks came after the frozen list: appended.
    v.extend(BlockRef::ALL.into_iter().filter(prism).map(named));
    v
}

/// Every block an address names.
fn blocks() -> Vec<EdBlock> {
    all_blocks().into_iter().flatten().collect()
}

#[test]
fn every_address_round_trips() {
    let mut n = 0;
    for at in blocks() {
        let mut i = 0;
        while let Some(id) = at.id_at(i) {
            i += 1;
            let a = EdAddr::new(at, id).unwrap();
            let text = a.to_string();
            assert_eq!(EdAddr::parse(text.as_bytes()), Some(a), "{text}");
            n += 1;
        }
    }
    assert!(n > 900, "{n}");
    assert_eq!(
        EdAddr::parse(b"PAD12_RT4.AMOUNT").map(|a| a.at()),
        Some(EdBlock::Pad(pad(12), PadBlock::Route(RouteId::ALL[3])))
    );
}

#[test]
fn idents_are_unique_in_every_block() {
    for at in blocks() {
        let mut seen = BTreeSet::new();
        let mut i = 0;
        while let Some(id) = at.id_at(i) {
            i += 1;
            let ident = EdAddr::new(at, id).unwrap().param().spec().unwrap().ident;
            assert!(seen.insert(ident), "{at} has two {ident}");
        }
    }
}

#[test]
fn bad_pad_and_kit_tokens_are_refused() {
    for bad in [
        "PAD0.LEVEL",
        "PAD13.LEVEL",
        "PAD01.LEVEL",
        "PAD.LEVEL",
        "PAD1_RT5.AMOUNT",
        "PAD1_RT0.AMOUNT",
        "PAD1_XYZ.LEVEL",
        "PAD1.CUTOFF",
        // A pad's filter holds only its six.
        "PAD1_FLT.LEVEL",
        "KIT.NOPE",
        "KIT.LEVEL",
    ] {
        assert_eq!(EdAddr::parse(bad.as_bytes()), None, "{bad}");
    }
    // The kit's and a pad's block are never a Sound block.
    assert_eq!(SoundBlock::new(BlockRef::Pad), None);
    // Nor a bus, the active Part's or a mirror: those are their own.
    for b in [
        BlockRef::Chorus,
        BlockRef::Part,
        BlockRef::PartMix(PartId::ALL[2]),
        BlockRef::Theme,
        BlockRef::Tempo,
    ] {
        assert_eq!(SoundBlock::new(b), None, "{b:?}");
    }
}

#[test]
fn block_tokens_are_frozen() {
    let mut text = String::new();
    for at in all_blocks() {
        text.push_str(&at.map_or("PART".to_string(), |b| b.to_string()));
        text.push('\n');
    }
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ed_block_tokens.txt");
    if std::env::var_os("BLESS").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
    // Appending is allowed; a shipped token never changes.
    assert!(
        text.starts_with(&on_disk) && !on_disk.is_empty(),
        "a token moved: BLESS=1 rewrites {}",
        path.display()
    );
}
