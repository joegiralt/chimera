// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ---------------------------------------------------------------------------
// Saved with the Part
// ---------------------------------------------------------------------------

#[test]
fn the_part_block_reads_and_writes_both() {
    let mut m = PartParams::for_part(0);
    m.set(PartParams::MAX_VOICES, 3.0);
    m.set(PartParams::RESERVE, 2.0);
    assert_eq!(m.voices().max, cap(3));
    assert_eq!(m.voices().reserve, reserve(2));
    assert_eq!(m.get(PartParams::MAX_VOICES), 3.0);
    assert_eq!(m.enum_ident(PartParams::MAX_VOICES), Some("3"));
    m.set(PartParams::MAX_VOICES, 0.0);
    assert_eq!(m.voices().max, MaxVoices::Auto);
    assert_eq!(m.enum_ident(PartParams::MAX_VOICES), Some("AUTO"));
    assert!(
        !m.set_enum_code(PartParams::RESERVE, MAX_VOICES as u8 + 1),
        "past the pool"
    );
    assert_eq!(m.voices().reserve, reserve(2));
}

#[test]
fn a_projects_limits_round_trip() {
    let (mut p, _) = Project::boxed();
    p.edit_part(part(4)).mix.set_voices(Asked {
        max: cap(5),
        reserve: reserve(3),
    });
    let f = common::project::encode(&p);
    let (mut q, _) = Project::boxed();
    q.edit_part(part(1)).mix.set_voices(capped(0, 1).1);
    common::project::decode(&f, &mut q).unwrap();
    assert_eq!(q.part(part(4)).mix.voices().max, cap(5));
    assert_eq!(q.part(part(4)).mix.voices().reserve, reserve(3));
    assert_eq!(q.part(part(1)).mix.voices(), Asked::AUTO, "the file's");
}

struct Mix<'a>(&'a mut PartParams);

impl BlockRead for Mix<'_> {
    fn block(&self, b: BlockRef) -> Option<BlockView<'_>> {
        (b == BlockRef::Part).then_some(BlockView::Plain(&*self.0))
    }
}

impl Blocks for Mix<'_> {
    fn block_mut(&mut self, b: BlockRef) -> Option<BlockViewMut<'_>> {
        (b == BlockRef::Part).then_some(BlockViewMut::Plain(&mut *self.0))
    }
}

/// An old project's Part record, ids 0–12 only, loads into the Part's
/// fresh mix (the codec resets it first): AUTO and 0.
#[test]
fn an_old_part_record_loads_auto_and_zero() {
    let mut sent = PartParams::for_part(2);
    sent.set_voices(Asked {
        max: cap(2),
        reserve: reserve(1),
    });
    let mut r = chimera_core::storage::RecordBuf::new();
    chimera_core::storage::encode_block(BlockRef::Part, &sent, None, &mut r);
    let new = r.as_slice();
    let (code, body) = new.split_first().unwrap();
    let mut old = vec![*code];
    // Ids 0–12 and the EQ's (ADR 0284), not ADR 0281's 13 and 14.
    let voices = PartParams::MAX_VOICES.0..=PartParams::RESERVE.0;
    for e in body.chunks(5).filter(|e| !voices.contains(&e[0])) {
        old.extend_from_slice(e);
    }
    assert_eq!(old.len(), new.len() - 10, "both entries were written");
    let mut got = PartParams::for_part(2);
    chimera_core::storage::decode_block(&old, &[], &[], Some(&mut Mix(&mut got))).unwrap();
    assert_eq!(got.voices(), Asked::AUTO);
    let mut got = PartParams::for_part(2);
    chimera_core::storage::decode_block(new, &[], &[], Some(&mut Mix(&mut got))).unwrap();
    assert_eq!(got, sent);
}
