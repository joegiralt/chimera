// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Why a Part is silent or quiet, said on screen: a TAPE key its source
//! refuses (private #1078), a LEVEL an expression plays down
//! (private #945). Bank 2's with `ui::notes` (its glob), its words named
//! statics.

use core::fmt::Write;

use crate::params::EngineType;
use crate::preset::Part;
use crate::project::Line;
use crate::ui::UiState;
use crate::ui::busy::Toast;
use crate::ui::fmt::FmtBuf;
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
