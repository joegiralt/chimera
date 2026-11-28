// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::hw::MAX_PARTS;
use crate::params::EngineType;
use crate::project::PartId;
use crate::ui::block_def::{ChainDef2, Move};
use crate::ui::block_registry::{self, MIXER_CHANNEL_CHAIN, MIXER_HOME, MIXER_PART};
use crate::ui::theme_settings::Pages;

use super::{EQ_PAGE, FX_FIRST_PAGE, Loc, MixPage, NavKey, PartChain, VOICES_PAGE};
use crate::ui::block_def::PageAt;

/// PLUS and MINUS in Part `p`'s mixer: PART, SENDS, then its FX, clamped;
/// other Parts' by MIX+B*n* (decided 2026-10-02).
pub(super) fn mix_walk(p: PartId, m: MixPage, d: i8) -> Loc {
    match (m, d > 0) {
        (MixPage::Part | MixPage::Voices | MixPage::Eq, true) => Loc::Part(p, MixPage::Sends),
        (MixPage::Sends, true) => Loc::Fx(p, FX_FIRST_PAGE),
        (_, false) => Loc::Part(p, MixPage::Part),
    }
}

/// Where a key on a mixer page goes between PART, VOICES and EQ (ADR
/// 0281, 0284).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MixStep {
    /// To this mixer page.
    ToPage(MixPage),
    /// Down past EQ to the Sound rung.
    ToSound,
    /// Not a step between them: the mixer's own rules.
    Pass,
}

/// A sub-page key on PART, VOICES or EQ.
pub(super) fn voices_step(m: MixPage, k: NavKey, pages: Pages) -> MixStep {
    let Some(mv) = sub_move(pages, k) else {
        return MixStep::Pass;
    };
    match (m, mv, pages) {
        (MixPage::Part, Move::Down, _) => MixStep::ToPage(MixPage::Voices),
        (MixPage::Voices, Move::Up, _) => MixStep::ToPage(MixPage::Part),
        (MixPage::Voices, Move::Down, _) => MixStep::ToPage(MixPage::Eq),
        (MixPage::Eq, Move::Up, _) => MixStep::ToPage(MixPage::Voices),
        // Under STACK, down is EDIT, the way to the Sound rung; under ROW
        // it is SEQ, and the mixer stays its top.
        (MixPage::Eq, Move::Down, Pages::Stack) => MixStep::ToSound,
        (MixPage::Eq, Move::Down, Pages::Row)
        | (MixPage::Part, Move::Up, _)
        | (
            MixPage::Part | MixPage::Voices | MixPage::Eq | MixPage::Sends,
            Move::Next | Move::Prev,
            _,
        )
        | (MixPage::Sends, Move::Down | Move::Up, _) => MixStep::Pass,
    }
}

pub(super) fn wrap(p: PartId, d: i8) -> PartId {
    PartId::ALL[step_wrapped(p.index() as i32, d as i32, MAX_PARTS)]
}

/// `at` moved `delta` round `len` places; 0 with none.
pub(crate) fn step_wrapped(at: i32, delta: i32, len: usize) -> usize {
    if len == 0 {
        0
    } else {
        (at + delta).rem_euclid(len as i32) as usize
    }
}

/// `at` moved `delta`, held to `0..len` (`len` at least 1).
pub(crate) fn step_clamped(at: usize, delta: i32, len: usize) -> usize {
    (at as i32 + delta).clamp(0, len as i32 - 1) as usize
}

/// What a key does on a chain's pages. PLUS and MINUS step the node.
/// Under STACK, EDIT is the next sub-page (down) and SEQ the previous (up)
/// (ADR 0081); ROW draws the pages left to right and the panel has EDIT
/// left of SEQ, so there EDIT is the previous and SEQ the next (ADR 0145).
/// The next wraps from the last to the first; the previous stops at the
/// first.
pub fn sub_move(pages: Pages, k: NavKey) -> Option<Move> {
    match (pages, k) {
        (_, NavKey::Plus) => Some(Move::Next),
        (_, NavKey::Minus) => Some(Move::Prev),
        (Pages::Stack, NavKey::Edit) | (Pages::Row, NavKey::SeqTap) => Some(Move::Down),
        (Pages::Stack, NavKey::SeqTap) | (Pages::Row, NavKey::Edit) => Some(Move::Up),
        _ => None,
    }
}

/// `k`'s step on `c` (`sub_move`), clamped along, wrapping down.
pub(super) fn page_step(c: &ChainDef2, at: PageAt, k: NavKey, pages: Pages) -> Option<PageAt> {
    let m = sub_move(pages, k)?;
    match c.step(at, m) {
        None if m == Move::Down => c.page(at.node() as usize, 0),
        to => to,
    }
}

/// Down onto REV › MORE 2 under a TYPE with no cells there goes on round
/// to REV; up never reaches it (it is the last).
pub(super) fn skip_empty_rev(
    from: PageAt,
    to: PageAt,
    m: Option<Move>,
    rev: crate::dsp::reverb::ReverbType,
) -> PageAt {
    use crate::ui::reverb_panel::{RevPage, shows};
    let more2 = MIXER_CHANNEL_CHAIN
        .def_at(to)
        .is_some_and(|d| d.id == block_registry::EFX_MORE2.id);
    if more2 && m == Some(Move::Down) && !shows(rev, RevPage::More2) {
        MIXER_CHANNEL_CHAIN
            .page(from.node() as usize, 0)
            .unwrap_or(to)
    } else {
        to
    }
}

/// Part `n`'s mixer place showing `at`: PART, SENDS or an FX page.
pub(super) fn mix_loc(n: PartId, at: PageAt) -> Loc {
    match at.node() as usize {
        MIXER_PART if at == VOICES_PAGE => Loc::Part(n, MixPage::Voices),
        MIXER_PART if at == EQ_PAGE => Loc::Part(n, MixPage::Eq),
        MIXER_PART => Loc::Part(n, MixPage::Part),
        MIXER_HOME => Loc::Part(n, MixPage::Sends),
        _ => Loc::Fx(n, at),
    }
}

/// The static chain definition for an engine.
pub fn chain_def_for(engine: EngineType) -> &'static ChainDef2 {
    PartChain::base(engine).def()
}
