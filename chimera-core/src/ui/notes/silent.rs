// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Why a Part is silent or quiet, said on screen: a TAPE key its source
//! refuses (private #1078), a LEVEL an expression plays down
//! (private #945); and the sources SOURCE offers a machine
//! (private #1082, ADR 0350). Bank 2's with `ui::notes` (its glob).

use core::fmt::Write;

use super::{W, word};
use crate::block::ParamId;
use crate::dsp::tape_engine::needs_ram;
use crate::dsp::tape_engine::params::TapeEngineParams;
use crate::params::EngineType;
use crate::part::PartParams;
use crate::preset::Part;
use crate::project::arena::{ARENA_BYTES, Cost};
use crate::project::{Line, LoadKind, PartId, Pool, Project};
use crate::storage::{SourceHead, SourceRef, Stem};
use crate::ui::UiState;
use crate::ui::busy::Toast;
use crate::ui::fmt::FmtBuf;
use crate::ui::source_cell::{HeadCache, SourceRow, held, refusal_words, wont_fit_words};
use crate::ui::tuning::{self, Tuned};
use crate::ui::view::SourceState;

/// A key on a TAPE Part with no source.
pub static PICK: &str = word(W::NoSource);
/// A key on a TAPE Part whose SOURCE sits on a card row MIX + PLUS loads.
pub static LOAD: &str = word(W::NotLoaded);

/// What the focus band says on a Part's `param`: MIXER › PRT's LEVEL
/// (`expression`), or SETTINGS › TUNING's cells (`tuning::note_in`).
pub(crate) fn part_note(tuned: &Tuned, param: ParamId, at: PartId, part: &Part) -> Option<Line> {
    match param {
        PartParams::LEVEL => expression(part),
        _ => tuning::note_in(tuned, param, at, part),
    }
}

/// What LEVEL's band says of `part` while an expression (CC 11, ADR 0263)
/// plays it down: `EXPRESSION 64 (CC 11)`.
fn expression(part: &Part) -> Option<Line> {
    let by = part.expression().lowered()?;
    let mut buf = FmtBuf::new();
    buf.write_str(word(W::Expression)).ok();
    crate::ui::fmt::fixed(&mut buf, f32::from(by.get()), 0, word(W::Control));
    Some(Line::new(buf.as_str()))
}

/// A live key the edited Part's TAPE refused since the last pass: why, as
/// a toast, over no other toast, and once: not again until the reason
/// changes or the page is left, so a clip on the Part doesn't keep it up.
/// `played` keeps the last Part that refused one: the edited Part, or one
/// layered on its channel.
#[inline(never)]
pub(crate) fn refused_key(ui: &mut UiState) {
    let at = ui.active_part;
    if let Some((on, reason)) = ui.src.told
        && (on != at || reason != ui.source_state().key())
    {
        ui.src.told = None;
    }
    let Some(refused) = crate::played::take_refused() else {
        return;
    };
    let (part, refused) = (ui.project.part(at), ui.project.part(refused));
    if part.sound.engine() != EngineType::Tape
        || refused.mix.channel != part.mix.channel
        || ui.src.told.is_some()
        || ui.toast.text().is_some()
    {
        return;
    }
    let Some(text) = why(ui) else { return };
    ui.src.told = Some((at, ui.source_state().key()));
    let ms = Toast::INFO_MS;
    ui.toast.show(Toast { text, ms });
}

/// Why the edited TAPE Part plays nothing; `None` while it would play.
pub fn why(ui: &UiState) -> Option<Line> {
    let mut buf = FmtBuf::new();
    Some(Line::new(match ui.source_state() {
        SourceState::Held { .. } | SourceState::Damaged => return None,
        SourceState::None => PICK,
        SourceState::Card {
            stem, cost, free, ..
        } => match ui.src.kind_in(&ui.project, ui.active_part, stem) {
            Some((_, LoadKind::Refused(why))) => refusal_words(why),
            Some(_) | None if cost > free => return Some(wont_fit_words(cost, free)),
            Some(_) | None => LOAD,
        },
        state @ (SourceState::Absent(_)
        | SourceState::NotWaveTable
        | SourceState::ZonesOnTron
        | SourceState::NeedsRam(_)
        | SourceState::Failed(_)) => {
            state.text(&mut buf);
            buf.as_str()
        }
    }))
}

/// What `offered` leaves of SOURCE's rows.
pub(crate) struct Offered {
    /// How many, from the first.
    pub kept: usize,
    /// Where SOURCE stands among them, if on one.
    pub stands: Option<usize>,
}

/// `steps`, SOURCE's rows, cut in place to those `part`'s machine can play
/// (ADR 0350) and the one it stands on: card row `at`, else the pool
/// source it plays.
#[inline(never)]
pub(crate) fn offered(
    steps: &mut [SourceRow],
    project: &Project,
    part: PartId,
    at: Option<Stem>,
    heads: &HeadCache,
) -> Offered {
    let sound = &project.part(part).sound;
    let tape = &sound.params.tape;
    let pool = project.pool();
    let mut out = Offered {
        kept: 0,
        stands: None,
    };
    for step in 0..steps.len() {
        let Some(&row) = steps.get(step) else { break };
        let (here, offered) = match row {
            SourceRow::Pool(id) => {
                let Some(source) = held(pool, id) else {
                    continue;
                };
                let playing = matches!(sound.source_ref(), Some(playing) if playing == source);
                (at.is_none() && playing, offers_held(tape, source, pool))
            }
            SourceRow::Card { stem, cost } => {
                let here = matches!(at, Some(at) if at == stem);
                let head = heads.get(stem);
                (here, offers_card(tape, cost, head.as_ref()))
            }
            SourceRow::Divider => continue,
        };
        if here {
            out.stands = Some(out.kept);
        }
        if (here || offered)
            && let Some(to) = steps.get_mut(out.kept)
        {
            *to = row;
            out.kept += 1;
        }
    }
    out
}

/// SOURCE offers the pool's `source` to a Part on `tape`: it plays there.
#[inline(always)]
fn offers_held(tape: &TapeEngineParams, source: SourceRef, pool: &Pool) -> bool {
    !matches!(
        SourceState::of(tape, Some(source), pool),
        SourceState::NotWaveTable | SourceState::ZonesOnTron | SourceState::NeedsRam(_)
    )
}

/// SOURCE offers a card file of `cost`, its `head` once read, to a Part on
/// `tape`: its shape plays there (`Way::plays`), and a machine that needs
/// its source in RAM is offered none the empty arena couldn't hold. Until
/// its head is read, a file's shape may play.
pub(crate) fn offers_card(tape: &TapeEngineParams, cost: Cost, head: Option<&SourceHead>) -> bool {
    let shape = match head {
        Some(head) => tape.way().plays(head.shape),
        None => true,
    };
    shape && (cost <= Cost::of(ARENA_BYTES) || needs_ram(tape).is_none())
}
