// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::EdAddr;
use super::super::value::find;
use super::{Pending, Taken, To};
use crate::addr::BlockRead;
use crate::dsp::algo::algorithms::AlgoId;
use crate::dsp::algo::kinds::OpKind;
use crate::project::Line;
use crate::project::PartId;
use crate::ui::UiState;
use crate::ui::{ed_cue, held, kit_groups, view};

/// `p` as a knob turn. A pad's is the selected pad's turn with its pad
/// selected for it, and the box's selection put back: the box never sees
/// it move, and the edit takes the knob's whole path (ADR 0280's CHOKE
/// check with it). The refusal said on the box, if it was refused.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.turn"))]
pub(super) fn turn(ui: &mut UiState, at: PartId, p: Pending) -> Option<Line> {
    let (a, pad) = (p.addr.param(), p.addr.pad());
    if let Taken::Orbit = p.taken {
        // Dimmed now (BPM under a MIDI clock): inert, as on the box.
        if !dimmed(ui, p.addr) {
            ed_cue::orbit_set(ui, a, p.to.stored());
        }
        return None;
    }
    if let Some(why) = refusal(ui, at, p) {
        // To the value it has: no change, the hold kept, nothing said.
        if unchanged(ui, at, p) {
            return None;
        }
        ed_cue::refused(ui, at, a, pad, why);
        return Some(why);
    }
    let to = p.to.stored();
    match pad {
        None => {
            ui.edit_to(at, a, to);
        }
        Some(n) => {
            let was = ui.project().selected_pad(at);
            ui.project_mut().select_pad(at, n);
            ui.edit_to(at, a, to);
            ui.project_mut().select_pad(at, was);
        }
    }
    ed_cue::landed(ui, at, a, pad);
    None
}

/// `a`'s cell is drawn dimmed and inert where a page shows it: BPM while a
/// MIDI clock leads (`view::is_dimmed`).
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.dimmed"))]
pub(super) fn dimmed(ui: &UiState, a: EdAddr) -> bool {
    let own = ui.cell_own();
    match find(ui, &own, a) {
        Some((def, i, ctx)) => view::is_dimmed(
            &view::view(def, i, &ctx),
            &ui.project().part(ui.active_part).sound,
            &ctx,
        ),
        None => false,
    }
}

/// `p` sets its Sound cell on Part `at` to the value stored there already.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.unchanged"))]
fn unchanged(ui: &UiState, at: PartId, p: Pending) -> bool {
    let a = p.addr.param();
    let params = &ui.project().part(at).sound.params;
    params
        .block(a.block)
        .is_some_and(|b| b.get(a.param) == p.to.stored())
}

/// Why the box refuses `p` before its write, as its toast reads: TAPE's
/// MODEL or DIRECTION onto what a streamed source can't play (the turn's
/// and a CC's check), or an operator kind or algorithm past the formant
/// budget (a CC's words), or a pad's CHOKE onto a 9th voice group
/// (kit_groups' words, ADR 0280); `None`: the write goes ahead.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.edits.refusal"))]
fn refusal(ui: &UiState, at: PartId, p: Pending) -> Option<Line> {
    // Each cell refused here is a choice: a number never reaches one.
    let To::Opt(i) = p.to else {
        return None;
    };
    let a = p.addr.param();
    let sound = &ui.project().part(at).sound;
    if a == held::CHOKE
        && let Some(n) = p.addr.pad()
    {
        return kit_groups::refuses(ui.project().kit(at), n, p.to.stored());
    }
    let src = ui.streams(at);
    if let Some(t) = held::TapeTurn::of(a, p.to.stored()) {
        return held::Pick::Tape(t).why(sound, src).map(held::reason);
    }
    let pick = match held::applies(a, false)? {
        held::Cell::Wave(op) => held::Pick::Wave(op, OpKind::clamped(i.get())),
        held::Cell::Alg(side) => held::Pick::Alg(side, AlgoId::clamped(i.get())),
    };
    pick.why(sound, src).map(|_| ed_cue::formant_full())
}
