// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::addr::{
    BusBlock, EdBlock, GlobalBlock, OrbitBlock, PadBlock, PartBlock, SoundBlock,
};
use super::super::schema::Schema;
use super::super::{EdAddr, describe};
use super::MASK_WORDS;
use crate::addr::BlockRef;
use crate::dsp::drum::types::PadId;
use crate::project::PartId;
use chimera_engine::params::EngineType;

/// Block `i` of schema `s`'s slots. An engine's: the Sound's in
/// `BlockRef::ALL` order, then on DRUM the kit's and each pad's in
/// `PadBlock::ALL` order. The mixer's: each Part's mix, each Part's sends,
/// then the buses. SETTINGS': THEME, MIDI CONFIG, RANDOMIZE.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.block_at"))]
pub(super) fn block_at(s: Schema, mut i: usize) -> Option<EdBlock> {
    let engine = match s {
        Schema::Engine(e) => e,
        // The matrix keeps no values: ROUTES keeps its cells. MIDI MAP's
        // are rows: MAP keeps a hash of them.
        Schema::Matrix(_) | Schema::Map => return None,
        Schema::Settings => return GlobalBlock::ALL.get(i).map(|&g| EdBlock::Global(g)),
        Schema::Orbit => return OrbitBlock::ALL.get(i).map(|&o| EdBlock::Orbit(o)),
        Schema::Mixer => {
            let parts = PartId::ALL.len();
            if let Some(&p) = PartId::ALL.get(i) {
                return Some(EdBlock::Part(p, PartBlock::Mix));
            }
            i -= parts;
            if let Some(&p) = PartId::ALL.get(i) {
                return Some(EdBlock::Part(p, PartBlock::Sends));
            }
            i -= parts;
            return BusBlock::ALL.get(i).map(|&b| EdBlock::Bus(b));
        }
    };
    let mut b = 0;
    while let Some(&r) = BlockRef::ALL.get(b) {
        b += 1;
        if let Some(s) = SoundBlock::new(r)
            && EdBlock::Sound(s).reachable(engine)
        {
            if i == 0 {
                return Some(EdBlock::Sound(s));
            }
            i -= 1;
        }
    }
    if engine != EngineType::Drum {
        return None;
    }
    if i == 0 {
        return SoundBlock::new(BlockRef::Kit).map(EdBlock::Sound);
    }
    i -= 1;
    let pad = *PadId::ALL.get(i / PadBlock::ALL.len())?;
    Some(EdBlock::Pad(
        pad,
        *PadBlock::ALL.get(i % PadBlock::ALL.len())?,
    ))
}

/// Slot `a` takes in `s`'s copy.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.slot_of"))]
fn slot_of(s: Schema, a: EdAddr) -> Option<usize> {
    let mut n = 0;
    let mut i = 0;
    while let Some(at) = block_at(s, i) {
        i += 1;
        if at == a.at() {
            return at.slot(a.id()).map(|k| n + k);
        }
        n += at.width();
    }
    None
}

/// The slots `describe` lists a param for: the editor is told only of what
/// it was told exists, and `set` takes only these. Built from `describe`'s
/// own walk, so the two can't disagree.
pub(crate) struct Described {
    schema: Schema,
    mask: [u32; MASK_WORDS],
}

impl Described {
    /// Note that `describe` lists `a`.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.mark"))]
    pub(crate) fn mark(&mut self, a: EdAddr) {
        if let Some(n) = slot_of(self.schema, a)
            && let Some(w) = self.mask.get_mut(n / 32)
        {
            *w |= 1 << (n % 32);
        }
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.has_slot"))]
    pub(super) fn has_slot(&self, n: usize) -> bool {
        self.mask
            .get(n / 32)
            .is_some_and(|w| w & (1 << (n % 32)) != 0)
    }

    /// `describe` lists `a` for this schema.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.has"))]
    pub(super) fn has(&self, a: EdAddr) -> bool {
        slot_of(self.schema, a).is_some_and(|n| self.has_slot(n))
    }

    /// A small schema's mask, kept as its first `K` words (SETTINGS'
    /// one, ORBIT's three): built once, from `describe`'s walk.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.kept"))]
    pub(super) fn kept<const K: usize>(s: Schema, kept: &mut Option<[u32; K]>) -> Described {
        let words = *kept.get_or_insert_with(|| {
            let b = Described::built(s);
            let mut w = [0; K];
            let mut i = 0;
            while i < K {
                w[i] = b.mask.get(i).copied().unwrap_or(0);
                i += 1;
            }
            w
        });
        let mut d = Described {
            schema: s,
            mask: [0; MASK_WORDS],
        };
        let mut i = 0;
        while i < K {
            if let Some(m) = d.mask.get_mut(i) {
                *m = words[i];
            }
            i += 1;
        }
        d
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.built"))]
    pub(super) fn built(s: Schema) -> Described {
        let mut d = Described {
            schema: s,
            mask: [0; MASK_WORDS],
        };
        describe::mark_described(s, &mut d);
        if let Schema::Mixer = s {
            describe::mark_described(Schema::Settings, &mut d);
        }
        d
    }
}

/// `d` for `s`: kept, else built now (another engine's dropped).
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.since.described_in")
)]
pub(super) fn described_in(d: &mut Option<Described>, s: Schema) -> &Described {
    if d.as_ref().is_some_and(|d| d.schema != s) {
        *d = None;
    }
    d.get_or_insert_with(|| Described::built(s))
}

/// How many slots `s`'s blocks take: for the test that `SLOTS` and
/// `MIXER_SLOTS` hold them.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_ed.since.slots_used")
)]
pub fn slots_used(s: Schema) -> usize {
    let mut n = 0;
    let mut i = 0;
    while let Some(at) = block_at(s, i) {
        i += 1;
        n += at.width();
    }
    n
}
