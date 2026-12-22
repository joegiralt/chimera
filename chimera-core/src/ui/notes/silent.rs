// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Why a Part is silent or quiet, said on screen: a TAPE key its source
//! refuses (private #1078), a LEVEL an expression plays down
//! (private #945); and the sources SOURCE offers a machine
//! (private #1082, ADR 0350). Bank 2's with `ui::notes` (its glob).

use core::fmt::Write;

use chimera_hal::units::Millis;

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
use crate::ui::source_cell::{
    HeadCache, Listed, SourceRow, UiFrames, held, refusal_words, wont_fit_words,
};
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

/// A refused key explained: on which Part, why, and for how long no key
/// has been refused since.
#[derive(Clone, Copy)]
pub(crate) struct Told {
    on: PartId,
    why: Reason,
    quiet: UiFrames,
}

/// With no refused key for this long, the next says why again: a key by
/// hand does, a clip on the Part speaks once.
const QUIET: Millis = Millis::new(5_000);

/// Why a key is refused, as one word: `Why`'s text, without the costs.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Reason(u32);

impl Reason {
    /// WON'T FIT, whatever it costs.
    const WONT_FIT: Reason = Reason(0);

    #[inline(always)]
    fn of(words: &str) -> Reason {
        Reason(crate::ui::region::settings_key(&[words.as_bytes()]))
    }
}

/// Why the edited TAPE Part plays nothing.
pub struct Why {
    words: Line,
    reason: Reason,
}

impl Why {
    fn of(words: &str) -> Why {
        Why {
            words: Line::new(words),
            reason: Reason::of(words),
        }
    }

    pub fn words(&self) -> &Line {
        &self.words
    }
}

/// A live key the edited Part's TAPE refused since the last pass: why, as
/// a toast, over no other toast, and once (`Told`): not again until the
/// reason changes, the page is left, or no key was refused for `QUIET`.
/// `played` keeps the last Part that refused one: the edited Part, or one
/// layered on its channel.
#[inline(never)]
pub(crate) fn refused_key(ui: &mut UiState) {
    let at = ui.active_part;
    let part = ui.project.part(at);
    let heard = match crate::played::take_refused() {
        Some(refused) => {
            part.sound.engine() == EngineType::Tape
                && ui.project.part(refused).mix.channel == part.mix.channel
        }
        None => false,
    };
    if !heard && ui.src.told.is_none() {
        return;
    }
    let now = why(ui);
    if let Some(told) = &mut ui.src.told {
        let quiet = told.quiet.next();
        let same = match &now {
            Some(now) => told.on == at && told.why == now.reason && !quiet.at_least(QUIET),
            None => false,
        };
        told.quiet = if heard { UiFrames::NONE } else { quiet };
        if same {
            return;
        }
        ui.src.told = None;
    }
    let Some(now) = now else { return };
    if !heard || ui.toast.text().is_some() {
        return;
    }
    ui.src.told = Some(Told {
        on: at,
        why: now.reason,
        quiet: UiFrames::NONE,
    });
    ui.toast.show(Toast {
        text: now.words,
        ms: Toast::INFO_MS,
    });
}

/// Why the edited TAPE Part plays nothing; `None` while it would play.
pub fn why(ui: &UiState) -> Option<Why> {
    let mut buf = FmtBuf::new();
    Some(Why::of(match ui.source_state() {
        SourceState::Held { .. } | SourceState::Damaged => return None,
        SourceState::None => PICK,
        SourceState::Card {
            stem, cost, free, ..
        } => {
            let kind = ui.src.kind_in(&ui.project, ui.active_part, stem);
            if let Some((_, LoadKind::Refused(why))) = kind {
                refusal_words(why)
            } else if cost > free {
                return Some(Why {
                    words: wont_fit_words(cost, free),
                    reason: Reason::WONT_FIT,
                });
            } else {
                LOAD
            }
        }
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
    card: &Listed,
) -> Offered {
    let sound = &project.part(part).sound;
    let tape = sound.params.tape();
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
                let offered = offers_card(tape, cost, head.as_ref());
                (here, offered && !card.refuses(stem, tape.takes()))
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
/// `tape`: its shape plays there (`Takes::plays`), and a machine that needs
/// its source in RAM is offered none the empty arena couldn't hold. Until
/// its head is read, a file's shape may play.
pub(crate) fn offers_card(tape: &TapeEngineParams, cost: Cost, head: Option<&SourceHead>) -> bool {
    let shape = match head {
        Some(head) => tape.takes().plays(head.shape),
        None => true,
    };
    shape && (cost <= Cost::of(ARENA_BYTES) || needs_ram(tape).is_none())
}
