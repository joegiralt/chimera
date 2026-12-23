// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::View;
use super::ctx::SlotCtx;
use crate::addr::{BlockRef, ParamAddr};
use crate::block::ValFmt;
use crate::dsp::chorus::MODE_NAMES;
use crate::dsp::drum::sound::RouteId;
use crate::dsp::drum::types::PadId;
use crate::dsp::reverb::ReverbType;
use crate::params::OutParams;
use crate::ui::block_def::BlockDef;
use crate::ui::hint::{self, Gesture, Hint};

/// PAD's numbers, as the band and the header write them.
pub static PAD_NUMBERS: [&str; PadId::ALL.len()] = [
    "01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11", "12",
];

/// ROUTE's numbers, 1–4.
pub const ROUTE_FMT: ValFmt = ValFmt::OneBased(RouteId::ALL.len() as u8 - 1);

/// MIX + MINUS / PLUS steps the pad on a pad's pages (ADR 0265).
pub const PAD_HINT: Hint = &[Gesture("MIX + -/+", "PAD")];
/// A PRISM tone page's cells: MIX + MINUS / PLUS steps the tone.
pub const TONE_HINT: Hint = &[Gesture("MIX + -/+", "TONE")];

/// TONE's letters, A–D.
pub static TONE_NAMES: [&str; crate::addr::Tone::ALL.len()] = ["A", "B", "C", "D"];

/// MIX + SEQ learns a CC on the cell (MIDI map spec § 4): every mappable
/// cell's hint, but where the cell's own gesture leaves no room on the line.
pub const LEARN: Gesture<'static> = Gesture("MIX + SEQ", "LEARNS A CC");
/// Every mappable cell's hint; PUSH ENCODERS' replaces it when on.
pub const LEARN_HINT: Hint = &[LEARN];

/// MIX + B*n* in the mixer keeps the page and opens Part *n*'s (ADR 0044).
const PART_JUMP: Gesture<'static> = Gesture("MIX + B1-6", "PART");
const PART_JUMP_HINT: Hint = &[PART_JUMP];
/// Learn's short form, where another gesture shares its line.
pub const LEARN_SHORT: Gesture<'static> = Gesture("MIX + SEQ", "LEARN");
const PART_JUMP_LEARN: Hint = &[PART_JUMP, LEARN_SHORT];

/// A mixer cell's hint: its own words where it has them, else the Part
/// jump, with learn's short form after it on a mapped cell.
pub fn mixer_hint(w: Words) -> Hint {
    match w {
        Words::Learn => PART_JUMP_LEARN,
        Words::Plain => PART_JUMP_HINT,
        w => w.hint(),
    }
}

/// A cell's own words by kind (ADR 0279): none, MIX + SEQ's learn, the
/// pad's step, or words of its own the band adds nothing beside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Words {
    Plain,
    Learn,
    Pad,
    Own(Hint),
}

impl Words {
    pub fn hint(self) -> Hint {
        match self {
            Words::Plain => hint::NONE,
            Words::Learn => LEARN_HINT,
            Words::Pad => PAD_HINT,
            Words::Own(h) => h,
        }
    }
}

/// The words of slot `v` on `def`: a Part cell on a pad's page (DRUM
/// FLT's FX TYPE and PLACE) steps the pad too (`edits_pad`).
pub fn cell_words(def: &BlockDef, v: &View, ctx: &SlotCtx) -> Words {
    match v.addr() {
        Some(a) if def.edits_pad() && !a.block.is_pad() && a != KIT_VARIETY => Words::Pad,
        _ => v.words(ctx),
    }
}

/// The reverb send's hint while bank 2 is closed: it plays nothing (private #547).
const REV_CLOSED: Hint = &[Gesture("REVERB ▸", crate::bank2::NEEDS_UPDATE)];

/// `words`, but the reverb send's say `NEEDS UPDATE` while bank 2 is
/// closed instead of naming a TYPE that can't play (private #547). `None`: a
/// build without bank 2.
pub fn closed_words(v: &View, words: Words, bank2: Option<crate::bank2::Bank2Status>) -> Words {
    let send = v.addr() == Some(ParamAddr::new(BlockRef::Out, OutParams::SEND3));
    if send && bank2.is_some_and(|b| !b.is_open()) {
        Words::Own(REV_CLOSED)
    } else {
        words
    }
}

pub(super) const REV_HINTS: [Hint; 6] = [
    &[Gesture("REVERB ▸", ReverbType::NAMES[0])],
    &[Gesture("REVERB ▸", ReverbType::NAMES[1])],
    &[Gesture("REVERB ▸", ReverbType::NAMES[2])],
    &[Gesture("REVERB ▸", ReverbType::NAMES[3])],
    &[Gesture("REVERB ▸", ReverbType::NAMES[4])],
    &[Gesture("REVERB ▸", ReverbType::NAMES[5])],
];

pub(super) const CHORUS_HINTS: [Hint; 6] = [
    &[Gesture("CHORUS ▸", MODE_NAMES[0])],
    &[Gesture("CHORUS ▸", MODE_NAMES[1])],
    &[Gesture("CHORUS ▸", MODE_NAMES[2])],
    &[Gesture("CHORUS ▸", MODE_NAMES[3])],
    &[Gesture("CHORUS ▸", MODE_NAMES[4])],
    &[Gesture("CHORUS ▸", MODE_NAMES[5])],
];

pub(super) const MUTE_HINT: Hint = &[Gesture("MIX + B1-5", "MUTES THAT RING")];
/// A pad's VARIETY and KIT VARIETY (ADR 0372): the pad step, as every
/// cell of their pages, and what each does to a hit.
pub const VARIETY_HINT: Hint = &[Gesture("MIX + -/+", "PAD"), Gesture("", "EACH HIT DIFFERS")];
pub const KIT_VARIETY_HINT: Hint = &[Gesture("MIX + -/+", "PAD"), Gesture("", "SCALES ALL PADS")];
/// The cells they're on.
pub const VARIETY: ParamAddr =
    ParamAddr::new(BlockRef::Pad, crate::dsp::drum::params::PadParams::VARIETY);
pub const KIT_VARIETY: ParamAddr =
    ParamAddr::new(BlockRef::Kit, crate::dsp::drum::params::KitParams::VARIETY);
/// RANDOMIZE's cells (ADR 0232): a turn rewrites the Part's Sound; on
/// DRUM its pad or kit, and TARGET picks which (ADR 0372).
pub const ROLL_HINT: Hint = &[Gesture("TURN", "ROLLS THE SOUND")];
pub const ROLL_KIT_HINT: Hint = &[Gesture("TURN", "ROLLS PAD OR KIT")];
pub const TARGET_HINT: Hint = &[Gesture("TURN", "PICKS PAD OR KIT")];
/// RANDOMIZE's TARGET cell: DRUM's only.
pub const RANDOM_TARGET: ParamAddr =
    ParamAddr::new(BlockRef::Random, crate::randomize::Randomize::TARGET);
/// START and END: MIX + a turn snaps to the next onset its way (private #698).
pub const ONSET_HINT: Hint = &[Gesture("MIX + TURN", "NEXT ONSET")];
/// SOURCE's hint on `part` when its streamed source's RAM heads are
/// another Part's (private #599): `notes`' answer, bank 2's. Closed, none.
pub(crate) fn heads_hint(
    p: &crate::project::Project,
    part: crate::project::PartId,
) -> Option<Hint> {
    let mut out = None;
    crate::bank2::ui_door(|u| u.notes(crate::ui::notes::Ask::Heads(p, part, &mut out)));
    out
}

/// SCRUB's FINGER at KEY POSITION (ADR 0205): a key places the finger,
/// which then moves from there.
pub const KEY_HINT: Hint = &[Gesture("KEYS", "PLACE THE FINGER")];
