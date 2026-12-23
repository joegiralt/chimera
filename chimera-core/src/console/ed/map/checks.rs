// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt::{self, Write};

use super::super::EdAddr;
use super::super::addr::{EdBlock, PartBlock};
use super::super::project::EdName;
use super::super::schema::Round;
use super::cmd::{EdRow, KeepMap, LearnCmd, MapCmd, MapField};
use super::hash::{Witness, witness};
use super::words::{InputTok, with_kind};
use super::{CtlNo, LearnNot, NotNow, Place, RowIx, learn_cell};
use crate::addr::BlockRef;
use crate::midi_map::{
    Binding, Cc14Msb, Feedback, Input, LearnCc, MAP_LEN, Mappable, MidiMap, Span,
};
use crate::name::SoundName;
use crate::project::PartId;
use crate::ui::UiState;
use crate::ui::ed_cue::{self};
use crate::ui::learn::Learn;
use crate::ui::midi::layer::MapMark;

/// What a queued `ed map`, `ed maps` or `ed learn` does in the UI pass.
#[derive(Clone, Copy)]
pub(crate) enum MapAct {
    Add {
        part: PartId,
        row: Binding,
    },
    Set {
        part: PartId,
        row: EdRow,
        was: Witness,
        field: MapField,
    },
    Rm {
        part: PartId,
        row: EdRow,
        was: Witness,
    },
    Pick {
        part: PartId,
        to: Option<SoundName>,
    },
    Keep {
        part: PartId,
        to: KeepMap,
    },
    /// Into the map picked when the pass runs, or into this one.
    Save {
        part: PartId,
        name: Option<SoundName>,
    },
    /// The map the answer checked, marked `was`, renamed: the Part on
    /// another by the card job, nothing is renamed (`CtlJob::RenameOf`).
    Rename {
        part: PartId,
        was: MapMark,
        name: SoundName,
    },
    /// `ed maps`.
    List,
    /// `ed learn`: armed on this cell of this Part, or ended. The Part is
    /// the one the answer checked it for: a box on another by the pass
    /// arms nothing.
    Learn(Option<(PartId, EdAddr)>),
}

/// The followed Part's row `r` now.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.row_at"))]
pub(super) fn row_at(ui: &UiState, p: PartId, r: EdRow) -> Option<Binding> {
    match r {
        EdRow::Sound(RowIx(i)) => own(ui, p).entries().get(usize::from(i)).copied(),
        EdRow::Map(RowIx(i)) => ed_cue::layer(ui, p).get(usize::from(i)),
    }
}

#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.own"))]
pub(super) fn own(ui: &UiState, p: PartId) -> MidiMap {
    ui.project().part(p).sound.map
}

/// `b` with `f` written, as B to F would leave it, or why not: B steps
/// only a CC or a 14-bit pair, E only along the control's legal kinds,
/// and nothing echoes to a SysEx row.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.edited"))]
pub(super) fn edited(b: Binding, f: MapField, r: EdRow) -> Result<Binding, NotNow> {
    let input = match f {
        MapField::Control(n @ CtlNo(c)) => match b.input {
            Input::Cc(_, k) => Input::Cc(LearnCc::new(c).ok_or(NotNow::NoControl(r, n))?, k),
            Input::Cc14(_, t) => Input::Cc14(Cc14Msb::new(c).ok_or(NotNow::NoControl(r, n))?, t),
            Input::Nrpn(..) | Input::Pressure(_) | Input::SysEx(_) => {
                return Err(NotNow::Fixed(r));
            }
        },
        MapField::Kind(k) => with_kind(b.input, k).ok_or(NotNow::NoKind(r, k))?,
        MapField::Min(_) | MapField::Max(_) | MapField::Echo(_) => b.input,
    };
    let span = match f {
        MapField::Min(Place(m)) => Span { min: m, ..b.span },
        MapField::Max(Place(m)) => Span { max: m, ..b.span },
        MapField::Control(_) | MapField::Kind(_) | MapField::Echo(_) => b.span,
    };
    let feedback = match (f, b.input) {
        (MapField::Echo(Feedback::Value), Input::SysEx(_)) => return Err(NotNow::NoEcho(r)),
        (MapField::Echo(e), _) => e,
        (MapField::Control(_) | MapField::Kind(_) | MapField::Min(_) | MapField::Max(_), _) => {
            b.feedback
        }
    };
    Ok(Binding {
        input,
        span,
        feedback,
        target: b.target,
    })
}

/// `t` as the followed Part `p`'s Sound binds it: `PART<n>.LEVEL` for the
/// Part's own, the Sound's or a bus's or a ring's own address else.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.addr_of"))]
fn addr_of(t: Mappable, p: PartId) -> Option<EdAddr> {
    let a = t.addr();
    match a.block {
        BlockRef::Part => EdAddr::new(EdBlock::Part(p, PartBlock::Mix), a.param),
        BlockRef::Modal
        | BlockRef::TapeEngine
        | BlockRef::Va
        | BlockRef::Algo
        | BlockRef::AlgoOp(_)
        | BlockRef::PrismTone(_)
        | BlockRef::PrismMod(_)
        | BlockRef::Filter
        | BlockRef::VoiceFx
        | BlockRef::Env(_)
        | BlockRef::Lfo(_)
        | BlockRef::Out
        | BlockRef::Pitch
        | BlockRef::Chorus
        | BlockRef::Delay
        | BlockRef::Reverb
        | BlockRef::Tape
        | BlockRef::Comp
        | BlockRef::Theme
        | BlockRef::Midi
        | BlockRef::PartMix(_)
        | BlockRef::OrbitChords
        | BlockRef::OrbitRing(_)
        | BlockRef::Tempo
        | BlockRef::Random
        | BlockRef::Pad
        | BlockRef::Kit
        | BlockRef::PadFilter
        | BlockRef::PadAmp
        | BlockRef::PadEnv
        | BlockRef::PadLfo
        | BlockRef::PadRoute(_) => EdAddr::shown(a, Round::Shared),
    }
}

/// `addr_of`'s token, `-` for a target protocol 4 can't name.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.target"))]
pub(super) fn target(t: Mappable, p: PartId, w: &mut dyn Write) -> fmt::Result {
    match addr_of(t, p) {
        Some(a) => a.write(w),
        None => w.write_char('-'),
    }
}

/// What a Sound row on Part `p` binds `a` to: a knob a control may drive
/// (`Mappable`), and a Part's own only for Part `p`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.bindable"))]
fn bindable(a: EdAddr, p: PartId) -> Option<Mappable> {
    match a.at() {
        EdBlock::Part(n, _) if n != p => None,
        EdBlock::Part(..)
        | EdBlock::Sound(_)
        | EdBlock::Pad(..)
        | EdBlock::Bus(_)
        | EdBlock::Global(_)
        | EdBlock::Orbit(_) => Mappable::new(a.param()),
    }
}

/// A map job (a save, a rename, a delete) waits for the card. A row's
/// edit or drop is never held up: it is the shared map's at once (ADR
/// 0323).
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.busy"))]
fn busy(ui: &UiState) -> bool {
    ed_cue::ctl_job(ui).is_some()
}

/// What `c` would do on the followed Part now, or why the box wouldn't.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.check"))]
pub(crate) fn check(c: MapCmd, ui: &UiState) -> Result<MapAct, NotNow> {
    let p = ui.active_part;
    match c {
        MapCmd::Add {
            input,
            target,
            span,
        } => {
            let t = bindable(target, p).ok_or(NotNow::Unbindable(target))?;
            let m = own(ui, p);
            if m.len() >= MAP_LEN && !m.entries().iter().any(|e| e.target == t) {
                return Err(NotNow::Full);
            }
            let row = Binding {
                input,
                target: t,
                span,
                feedback: Feedback::Off,
            };
            Ok(MapAct::Add { part: p, row })
        }
        MapCmd::Set { row, field } => {
            let b = row_at(ui, p, row).ok_or(NotNow::NoRow(row))?;
            edited(b, field, row)?;
            Ok(MapAct::Set {
                part: p,
                row,
                was: witness(&b),
                field,
            })
        }
        MapCmd::Rm { row, input, target } => {
            let b = row_at(ui, p, row).ok_or(NotNow::NoRow(row))?;
            if InputTok::of(b.input) != input || addr_of(b.target, p) != Some(target) {
                return Err(NotNow::NotThatRow(row));
            }
            Ok(MapAct::Rm {
                part: p,
                row,
                was: witness(&b),
            })
        }
        MapCmd::Pick(None) => Ok(MapAct::Pick { part: p, to: None }),
        MapCmd::Pick(Some(n)) => {
            let n = n.get();
            match listed(ui, n) {
                true => Ok(MapAct::Pick {
                    part: p,
                    to: Some(n),
                }),
                false => Err(NotNow::NotListed),
            }
        }
        MapCmd::Keep(to) => Ok(MapAct::Keep { part: p, to }),
        MapCmd::Save(name) => {
            if name.is_none() && ui.project().controller(p).is_none() {
                return Err(NotNow::NoPick);
            }
            if busy(ui) {
                return Err(NotNow::Busy);
            }
            Ok(MapAct::Save {
                part: p,
                name: name.map(EdName::get),
            })
        }
        MapCmd::Rename(n) => {
            let Some(was) = ui.project().controller(p) else {
                return Err(NotNow::NoPick);
            };
            if busy(ui) {
                return Err(NotNow::Busy);
            }
            Ok(MapAct::Rename {
                part: p,
                was: MapMark::of(was),
                name: n.get(),
            })
        }
    }
}

/// Map `n` is among the card's maps as last listed.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.listed"))]
pub(super) fn listed(ui: &UiState, n: SoundName) -> bool {
    // A loop: a slice's `contains` is a core instance bank 1 would hold.
    let l = ed_cue::maps(ui).unwrap_or(&[]);
    let mut i = 0;
    while let Some(&x) = l.get(i) {
        if same_name(x, Some(n)) {
            return true;
        }
        i += 1;
    }
    false
}

/// `a` and `b` the same map, or both none: by their bytes (`Option`'s
/// `eq` would be an instance bank 1 holds).
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.same_name"))]
pub(super) fn same_name(a: Option<SoundName>, b: Option<SoundName>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.padded() == b.padded(),
        (None, None) => true,
        (Some(_), None) | (None, Some(_)) => false,
    }
}

/// `ed learn`'s act, or why not: `listed` says whether `describe` lists
/// the address for the followed Part.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.learn_check"))]
pub(crate) fn learn_check(c: LearnCmd, ui: &UiState, listed: bool) -> Result<MapAct, LearnNot> {
    if let Learn::Pointing(_) = ui.learn() {
        return Err(LearnNot::Pointing);
    }
    let a = match c {
        LearnCmd::Off => return Ok(MapAct::Learn(None)),
        LearnCmd::At(a) => a,
    };
    match a.at() {
        EdBlock::Global(_) | EdBlock::Orbit(_) => return Err(LearnNot::NoPage(a)),
        EdBlock::Sound(_) | EdBlock::Pad(..) | EdBlock::Part(..) | EdBlock::Bus(_) => {}
    }
    if !listed {
        return Err(LearnNot::NotHere(a));
    }
    if Mappable::new(a.param()).is_none() {
        return Err(LearnNot::NotMappable(a));
    }
    match learn_cell(ui, a) {
        Some(c) => Ok(MapAct::Learn(Some((c.part, a)))),
        None => Err(LearnNot::NoPage(a)),
    }
}
