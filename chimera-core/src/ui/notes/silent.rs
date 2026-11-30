// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Why a Part is silent or quiet, said on screen: a TAPE key its source
//! refuses (private #1078), a LEVEL an expression plays down
//! (private #945); and the sources SOURCE offers a machine
//! (private #1082, ADR 0350). Bank 2's with `ui::notes` (its glob), its words named statics.

use core::fmt::Write;

use crate::dsp::tape_engine::params::TapeEngineParams;
use crate::dsp::tape_engine::read::Shape;
use crate::dsp::tape_engine::{Way, needs_ram};
use crate::params::EngineType;
use crate::preset::Part;
use crate::project::arena::{ARENA_BYTES, Cost};
use crate::project::{Line, PartId, Pool, Project};
use crate::storage::{SourceHead, SourceRef, Stem};
use crate::ui::UiState;
use crate::ui::busy::Toast;
use crate::ui::fmt::FmtBuf;
use crate::ui::source_cell::{HeadCache, SourceRow};
use crate::ui::view::SourceState;

static EXPRESSION_BYTES: [u8; 11] = *b"EXPRESSION ";
static CONTROL_BYTES: [u8; 8] = *b" (CC 11)";
static PICK_BYTES: [u8; 40] = *b"NO SOURCE: PICK ONE, MIX + PLUS LOADS IT";
static LOAD_BYTES: [u8; 33] = *b"NOT LOADED \xc2\xb7 MIX + PLUS LOADS IT";
static EXPRESSION: &str = text(&EXPRESSION_BYTES);
static CONTROL: &str = text(&CONTROL_BYTES);
/// A key on a TAPE Part with no source.
pub static PICK: &str = text(&PICK_BYTES);
/// A key on a TAPE Part whose SOURCE sits on a card row it hasn't loaded.
pub static LOAD: &str = text(&LOAD_BYTES);

/// `bytes`' words; all are UTF-8 (`the_silent_toasts_fit`).
const fn text(bytes: &'static [u8]) -> &'static str {
    match core::str::from_utf8(bytes) {
        Ok(words) => words,
        Err(_) => "",
    }
}

/// What LEVEL's band says of `part` while an expression (CC 11, ADR 0263)
/// plays it down: `EXPRESSION 64 (CC 11)`.
pub(crate) fn expression(part: &Part) -> Option<Line> {
    let by = part.expression();
    if by == crate::part::FULL_EXPRESSION {
        return None;
    }
    let mut buf = FmtBuf::new();
    buf.write_str(EXPRESSION).ok();
    crate::ui::fmt::fixed(&mut buf, f32::from(by), 0, CONTROL);
    Some(Line::new(buf.as_str()))
}

/// A live key the edited Part's TAPE refused since the last pass: why, as
/// a toast, once while it is up. `played` keeps the last Part that refused
/// one: the edited Part, or one layered on its channel.
#[inline(never)]
pub(crate) fn refused_key(ui: &mut UiState) {
    let Some(refused) = crate::played::take_refused() else {
        return;
    };
    let (at, refused) = (ui.project.part(ui.active_part), ui.project.part(refused));
    if at.sound.engine() != EngineType::Tape || refused.mix.channel != at.mix.channel {
        return;
    }
    let mut buf = FmtBuf::new();
    let why = match ui.source_state() {
        // Playing by now.
        SourceState::Held { .. } | SourceState::Damaged => return,
        SourceState::None => PICK,
        SourceState::Card { .. } => LOAD,
        state @ (SourceState::Absent(_)
        | SourceState::NotWaveTable
        | SourceState::ZonesOnTron
        | SourceState::NeedsRam(_)
        | SourceState::Failed(_)) => {
            state.text(&mut buf);
            buf.as_str()
        }
    };
    let text = Line::new(why);
    if !ui.toast.shows(&text) {
        let ms = Toast::INFO_MS;
        ui.toast.show(Toast { text, ms });
    }
}

/// `steps`, SOURCE's first `count` rows, cut in place to those `part`'s machine can play
/// (ADR 0350) and the one it stands on: card row `at`, else the pool
/// source it plays. How many, and where it stands.
#[inline(never)]
pub(crate) fn offered(
    steps: &mut [SourceRow],
    count: usize,
    project: &Project,
    part: PartId,
    at: Option<Stem>,
    heads: &HeadCache,
) -> (usize, Option<usize>) {
    let sound = &project.part(part).sound;
    let tape = &sound.params.tape;
    let pool = project.pool();
    let (mut kept, mut stands) = (0, None);
    let mut step = 0;
    while step < count {
        let Some(&row) = steps.get(step) else { break };
        step += 1;
        let (here, offered) = match row {
            SourceRow::Pool(id) => {
                let held = pool.source(id).filter(|row| !row.absent()).map(|row| row.r);
                let Some(held) = held else { continue };
                let playing = matches!(sound.source_ref(), Some(playing) if playing == held);
                (at.is_none() && playing, offers_held(tape, held, pool))
            }
            SourceRow::Card { stem, cost } => {
                let here = matches!(at, Some(at) if at == stem);
                let head = heads.get(stem);
                (here, offers_card(tape, cost, head.as_ref()))
            }
            SourceRow::Divider => continue,
        };
        if here {
            stands = Some(kept);
        }
        if (here || offered)
            && let Some(to) = steps.get_mut(kept)
        {
            *to = row;
            kept += 1;
        }
    }
    (kept, stands)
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
/// `tape`: its shape plays there, and a machine that needs its source in
/// RAM is offered none the empty arena couldn't hold. Until its head is
/// read, a file's shape may play.
pub(crate) fn offers_card(tape: &TapeEngineParams, cost: Cost, head: Option<&SourceHead>) -> bool {
    let shape = match (head, tape.way()) {
        (Some(head), Way::Wave) => head.shape == Shape::Transwave,
        (Some(head), Way::Tron) => head.shape != Shape::ZoneSet,
        _ => true,
    };
    shape && (cost <= Cost::of(ARENA_BYTES) || needs_ram(tape).is_none())
}
