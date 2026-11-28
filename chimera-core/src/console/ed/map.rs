// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! MIDI MAP (ADR 0289, slice 4): `ed describe MAP` from the binding
//! model's tables, `since`'s MAP section, `ed map …`, `ed maps` and
//! `ed learn`. A row is ADR 0217's `Binding`; the Part's own rows are its
//! Sound's (`S<i>`), its controller map's are `M<i>` (ADR 0226). Every
//! word is the box's own (`ui::midi::page::text`, spaces as `-`). Commands
//! are typed here, checked against the box now (`check`), queued, and
//! applied in the UI pass through MIDI MAP's own writes (`apply`): learn's
//! `MidiMap::learn`, the page's B to F, DELETE's drop, row 0's pick, KEEP
//! MAP, save and rename, MIX + SEQ's arming.

use core::fmt::{self, Write};

use super::EdAddr;
use super::addr::EdBlock;
use super::lit::{QUOTE, QUOTE_SHUT, UNQUOTE, lit, quoted, text, uint};
use crate::midi_map::ctl::MAP_ROWS;
use crate::midi_map::{Binding, Cc14Msb, Feedback, LearnCc, MAP_LEN, MidiMap, Span};
use crate::project::PartId;
use crate::ui::UiState;
use crate::ui::ed_cue::{self, CellSlot, LearnAt, LearnOn, Pass};
use crate::ui::learn::Learn;
use crate::ui::midi::layer::{CtlJob, shadowed};

mod checks;
mod cmd;
mod hash;
mod words;

pub(super) use checks::{MapAct, check, learn_check};
use checks::{edited, listed, own, row_at, same_name, target};
pub use cmd::{EdRow, KeepMap, LearnCmd, MapCmd, MapRefusal};
use hash::witness;
pub(super) use hash::{learn_hash, rows_hash};
use words::{Form, with_kind, words};
pub use words::{InputTok, MapKind};

/// A row's place in its list: below `MAP_LEN` for a Sound's, `MAP_ROWS`
/// for a controller map's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowIx(u8);

impl RowIx {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.row_index"))]
    pub(crate) const fn index(self) -> usize {
        self.0 as usize
    }
}

const _: () = assert!(MAP_ROWS <= u8::MAX as usize);

/// A control's number, `ed map set <row> control`: 0..127, the row's
/// control deciding which it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CtlNo(u8);

/// A span's place, 0..255 (`Span`'s).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place(u8);

/// Why the box wouldn't take an `ed map` now: each its own `ERR`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NotNow {
    NoRow(EdRow),
    NotThatRow(EdRow),
    Unbindable(EdAddr),
    Full,
    Fixed(EdRow),
    NoControl(EdRow, CtlNo),
    NoKind(EdRow, MapKind),
    /// A SysEx row: nothing can send it back.
    NoEcho(EdRow),
    Busy,
    NotListed,
    NoPick,
}

impl NotNow {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.not_now"))]
    pub(super) fn write(self, w: &mut dyn Write) -> fmt::Result {
        match self {
            NotNow::NoRow(r) => {
                w.write_str(HAS_NO.get())?;
                r.write(w)?;
                w.write_str(super::lit::HERE.get())
            }
            NotNow::NotThatRow(r) => {
                w.write_str(RM_HEAD.get())?;
                r.write(w)?;
                w.write_str(NOT_THAT.get())
            }
            NotNow::Unbindable(a) => {
                w.write_str(CANT_BIND.get())?;
                a.write(w)?;
                w.write_char('\n')
            }
            NotNow::Full => w.write_str(FULL.get()),
            NotNow::Fixed(r) => {
                w.write_str(SET_HEAD.get())?;
                r.write(w)?;
                w.write_str(FIXED.get())
            }
            NotNow::NoControl(r, CtlNo(n)) => {
                w.write_str(SET_HEAD.get())?;
                r.write(w)?;
                w.write_str(NO_CONTROL.get())?;
                uint(w, u32::from(n))?;
                w.write_char('\n')
            }
            NotNow::NoKind(r, k) => {
                w.write_str(SET_HEAD.get())?;
                r.write(w)?;
                w.write_str(NO_KIND.get())?;
                k.write(w)?;
                w.write_char('\n')
            }
            NotNow::NoEcho(r) => {
                w.write_str(SET_HEAD.get())?;
                r.write(w)?;
                w.write_str(NO_ECHO.get())
            }
            NotNow::Busy => w.write_str(BUSY.get()),
            NotNow::NotListed => w.write_str(NOT_LISTED.get()),
            NotNow::NoPick => w.write_str(NO_PICK.get()),
        }
    }
}

/// Why `ed learn` can't arm: each its own `ERR`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LearnNot {
    NotHere(EdAddr),
    /// ORBIT's or SETTINGS': learn arms on a Part's pages (ADR 0139).
    NoPage(EdAddr),
    NotMappable(EdAddr),
    /// MIDI MAP's pointing: MIX + SEQ does nothing then (ADR 0288).
    Pointing,
}

impl LearnNot {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.learn_not"))]
    pub(super) fn write(self, w: &mut dyn Write) -> fmt::Result {
        let (a, tail) = match self {
            LearnNot::Pointing => return w.write_str(LEARN_POINTING.get()),
            LearnNot::NotHere(a) => {
                w.write_str(LEARN_HAS_NO.get())?;
                a.write(w)?;
                return w.write_str(super::lit::HERE.get());
            }
            LearnNot::NoPage(a) => (a, NO_PAGE.get()),
            LearnNot::NotMappable(a) => (a, NOT_MAPPABLE.get()),
        };
        w.write_str(LEARN_HEAD.get())?;
        a.write(w)?;
        w.write_str(tail)
    }
}

/// Where learn arms for `a`: its Part, its page's chain (the Part's own,
/// or its mixer's) and the page's def and slot showing it; `None` for a
/// cell no Part page shows (SETTINGS', a pad's).
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.learn_cell"))]
fn learn_cell(ui: &UiState, a: EdAddr) -> Option<LearnAt> {
    let (p, on) = match a.at() {
        EdBlock::Sound(_) => (ui.active_part, LearnOn::Own),
        EdBlock::Part(n, _) => (n, LearnOn::Mixer),
        EdBlock::Bus(_) => (ui.active_part, LearnOn::Mixer),
        EdBlock::Pad(..) | EdBlock::Global(_) | EdBlock::Orbit(_) => return None,
    };
    let (def, slot, _) = super::value::find(ui, &ui.cell_own(), a)?;
    Some(LearnAt {
        part: p,
        on,
        def,
        slot: CellSlot::new(slot)?,
    })
}

/// `a` in the UI pass, through MIDI MAP's own writes: it waits (a listing
/// behind a map job, learn behind a load), else is done. A row changed
/// since it was taken writes nothing.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.apply"))]
pub(super) fn apply(ui: &mut UiState, a: MapAct) -> Pass {
    match a {
        MapAct::Add { part, row } => {
            let mut m = own(ui, part);
            if m.learn(row.input, row.target).is_ok() {
                let mut i = 0;
                while i < m.len() {
                    if m.entries()[i].target == row.target {
                        m.set(i, row);
                    }
                    i += 1;
                }
                ed_cue::set_own(ui, part, m);
            }
        }
        MapAct::Set {
            part,
            row,
            was,
            field,
        } => {
            if let Some(b) = row_at(ui, part, row).filter(|b| witness(b) == was)
                && let Ok(to) = edited(b, field, row)
            {
                match row {
                    EdRow::Sound(RowIx(i)) => {
                        let mut m = own(ui, part);
                        m.set(usize::from(i), to);
                        ed_cue::set_own(ui, part, m);
                    }
                    EdRow::Map(i) => {
                        ed_cue::layer_edit(ui, part, i, b, to);
                    }
                }
            }
        }
        MapAct::Rm { part, row, was } => {
            if let Some(b) = row_at(ui, part, row).filter(|b| witness(b) == was) {
                match row {
                    EdRow::Sound(RowIx(i)) => {
                        ed_cue::set_own(ui, part, without(&own(ui, part), usize::from(i)));
                    }
                    EdRow::Map(_) => ed_cue::ctl_ask(ui, CtlJob::Drop(part, b)),
                }
            }
        }
        MapAct::Pick { part, to } => {
            let ok = match to {
                Some(n) => listed(ui, n),
                None => true,
            };
            if ok && !same_name(ui.project().controller(part), to) {
                ui.project_mut().set_controller(part, to);
            }
        }
        MapAct::Keep { part, to } => ed_cue::keep(ui, part, to),
        MapAct::Save { part, name } => {
            if let Some(n) = name.or(ui.project().controller(part)) {
                ed_cue::ctl_ask(ui, CtlJob::Save(part, n));
            }
        }
        MapAct::Rename { part, was, name } => {
            ed_cue::ctl_ask(ui, CtlJob::RenameOf(part, name, was));
        }
        MapAct::List => return ed_cue::ask_maps(ui),
        MapAct::Learn(None) => return ed_cue::learn(ui, None),
        MapAct::Learn(Some((part, a))) => {
            let cell = learn_cell(ui, a);
            return match cell {
                Some(c) if c.part == part => ed_cue::learn(ui, Some(c)),
                Some(_) | None => Pass::Done,
            };
        }
    }
    Pass::Done
}

/// `m` without row `i`, learn order kept: DELETE's drop (`MidiMap::remove`),
/// rebuilt here by learn's writes, as `remove`'s `copy_within` would be an
/// instance bank 1 holds.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.without"))]
fn without(m: &MidiMap, i: usize) -> MidiMap {
    let mut out = core::mem::MaybeUninit::<MidiMap>::uninit();
    // SAFETY: `empty_at` writes the whole map at `out`'s place.
    let mut out = unsafe {
        MidiMap::empty_at(out.as_mut_ptr());
        out.assume_init()
    };
    for (j, e) in m.entries().iter().enumerate() {
        if j != i && out.learn(e.input, e.target).is_ok() {
            out.set(out.len() - 1, *e);
        }
    }
    out
}

/// MAP's header and rows: `map <n> <"<name>"|none> keep <on|off>`, the
/// Sound's rows, then the controller map's.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.rows"))]
pub(super) fn rows(ui: &UiState, w: &mut dyn Write) -> fmt::Result {
    let p = ui.active_part;
    w.write_str(MAP_HEAD.get())?;
    uint(w, u32::from(p.number()))?;
    match ui.project().controller(p) {
        Some(n) => {
            w.write_str(QUOTE.get())?;
            text(w, n.as_str())?;
            w.write_char('"')?;
        }
        None => w.write_str(NONE_SP.get())?,
    }
    w.write_str(KEEP_HEAD.get())?;
    w.write_str(match ed_cue::keeps(ui, p) {
        true => ON.get(),
        false => OFF.get(),
    })?;
    w.write_char('\n')?;
    let engine = ui.project().part(p).sound.engine();
    let mine = own(ui, p);
    let layer = ed_cue::layer(ui, p);
    for (i, b) in mine.entries().iter().enumerate() {
        let st = match b.target.live(engine) {
            true => Status::Live,
            false => Status::Dead,
        };
        row(EdRow::Sound(RowIx(i as u8)), b, p, st, w)?;
    }
    for (i, b) in layer.rows().enumerate() {
        let b = &b;
        let st = match (b.target.live(engine), shadowed(&mine, b)) {
            (false, _) => Status::Dead,
            (true, true) => Status::Shadowed,
            (true, false) => Status::Live,
        };
        row(EdRow::Map(RowIx(i as u8)), b, p, st, w)?;
    }
    Ok(())
}

/// A row as the Part plays it: its engine reads it, a Sound row holds its
/// control (a map row's, ADR 0226), or its engine doesn't read it.
#[derive(Clone, Copy)]
enum Status {
    Live,
    Shadowed,
    Dead,
}

/// `row <S<i>|M<i>> <input> <kind> <addr> <min> <max> <on|off> <status>`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.row"))]
fn row(r: EdRow, b: &Binding, p: PartId, st: Status, w: &mut dyn Write) -> fmt::Result {
    w.write_str(ROW.get())?;
    r.write(w)?;
    w.write_char(' ')?;
    InputTok::of(b.input).write(w)?;
    w.write_char(' ')?;
    MapKind::of(b.input).write(w)?;
    w.write_char(' ')?;
    target(b.target, p, w)?;
    w.write_char(' ')?;
    uint(w, u32::from(b.span.min))?;
    w.write_char(' ')?;
    uint(w, u32::from(b.span.max))?;
    w.write_char(' ')?;
    w.write_str(match b.feedback {
        Feedback::Value => ON.get(),
        Feedback::Off => OFF.get(),
    })?;
    w.write_str(match st {
        Status::Live => LIVE.get(),
        Status::Shadowed => SHADOWED.get(),
        Status::Dead => DEAD.get(),
    })
}

/// `learn <off|armed <addr>|sensing S<i>|pointing> "<note>"`: the box's
/// learn, and its focus band's words.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.learn_line"))]
pub(super) fn learn_line(ui: &UiState, w: &mut dyn Write) -> fmt::Result {
    w.write_str(LEARN_LINE.get())?;
    match ui.learn() {
        Learn::Off => {
            w.write_str(OFF.get())?;
            return quoted(w, "");
        }
        Learn::Armed { part, .. } => {
            w.write_str(ARMED.get())?;
            match ed_cue::learn_target(ui) {
                Some(t) => target(t, part, w)?,
                None => w.write_char('-')?,
            }
        }
        Learn::Sensing { entry, .. } => {
            w.write_str(SENSING.get())?;
            EdRow::Sound(RowIx(entry)).write(w)?;
        }
        Learn::Pointing(_) => w.write_str(POINTING.get())?,
    }
    match ed_cue::learn_note(ui) {
        Some(t) => quoted(w, t.as_str()),
        None => quoted(w, ""),
    }
}

/// `mapfile "<name>"`, each of the card's maps as last listed.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.files"))]
pub(super) fn files(ui: &UiState, w: &mut dyn Write) -> fmt::Result {
    for n in ed_cue::maps(ui).unwrap_or(&[]).iter().flatten() {
        w.write_str(MAPFILE.get())?;
        quoted(w, n.as_str())?;
    }
    Ok(())
}

/// `ed describe MAP 0`: the binding grammar from the tables. Each input
/// form with its kinds in E's cycle (`Input::kinds`), each kind's words,
/// the CCs a binding may take (`LearnCc`), a 14-bit pair's MSBs, the
/// span's places and the rows each list holds.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.describe"))]
pub(super) fn describe(w: &mut dyn Write) -> fmt::Result {
    w.write_str(MAP_PAGE.get())?;
    for f in Form::ALL {
        let Some(i) = f.sample() else {
            continue;
        };
        w.write_str(INPUT_HEAD.get())?;
        w.write_str(f.token())?;
        // `Input::kinds`' cycle: the kinds `Input` can hold on this
        // control, in `MapKind::ALL`'s order, which is E's (a test holds
        // the two equal; `kinds` itself would be an instance bank 1 holds).
        for k in MapKind::ALL {
            if with_kind(i, k).is_some() {
                w.write_char(' ')?;
                k.write(w)?;
            }
        }
        w.write_char('\n')?;
    }
    for k in MapKind::ALL {
        let t = words(k.sample());
        w.write_str(KIND_HEAD.get())?;
        k.write(w)?;
        w.write_str(QUOTE.get())?;
        text(w, t.head.as_str())?;
        w.write_str(QUOTE_SHUT.get())?;
        w.write_char('"')?;
        text(w, t.tail.as_str())?;
        w.write_str(UNQUOTE.get())?;
    }
    w.write_str(CCS.get())?;
    let mut n = 0u8;
    while n <= 127 {
        if LearnCc::new(n).is_some() {
            w.write_char(' ')?;
            uint(w, u32::from(n))?;
        }
        n += 1;
    }
    w.write_char('\n')?;
    w.write_str(MSBS.get())?;
    let mut n = 0u8;
    while n <= 127 {
        if Cc14Msb::new(n).is_some() {
            w.write_char(' ')?;
            uint(w, u32::from(n))?;
        }
        n += 1;
    }
    w.write_char('\n')?;
    w.write_str(SPAN.get())?;
    uint(w, u32::from(Span::FULL.min))?;
    w.write_char(' ')?;
    uint(w, u32::from(Span::FULL.max))?;
    w.write_char('\n')?;
    w.write_str(ROWS.get())?;
    uint(w, MAP_LEN as u32)?;
    w.write_char('\n')?;
    // The controller map's rows: a flat list (ADR 0323).
    w.write_str(MAPROWS.get())?;
    uint(w, MAP_ROWS as u32)?;
    w.write_char('\n')
}

lit!(CC = "CC");
lit!(CC14 = "CC14");
lit!(NRPN = "NRPN");
lit!(PRESS = "PRESS");
lit!(SYSEX = "SYSEX");
lit!(ADD = "add");
lit!(SET = "set");
lit!(RM = "rm");
lit!(PICK = "pick");
lit!(KEEP = "keep");
lit!(SAVE = "save");
lit!(RENAME = "rename");
lit!(NONE = "none");
lit!(ON = "on");
lit!(OFF = "off");
lit!(CONTROL = "control");
lit!(MIN = "min");
lit!(MAX = "max");
lit!(INPUT = "input");
lit!(ECHO = "echo");
lit!(MAP_PAGE = "page 0 MAP of 1\n");
lit!(INPUT_HEAD = "input ");
lit!(KIND_HEAD = "kind ");
lit!(CCS = "ccs");
lit!(MSBS = "msbs");
lit!(SPAN = "span ");
lit!(ROWS = "rows ");
lit!(MAPROWS = "maprows ");
lit!(
    /// MAP's header's head, whole.
    MAP_HEAD = "map "
);
lit!(NONE_SP = " none");
lit!(KEEP_HEAD = " keep ");
lit!(ROW = "row ");
lit!(LIVE = " live\n");
lit!(SHADOWED = " shadowed\n");
lit!(DEAD = " dead\n");
lit!(LEARN_LINE = "learn ");
lit!(ARMED = "armed ");
lit!(SENSING = "sensing ");
lit!(POINTING = "pointing");
lit!(MAPFILE = "mapfile");
lit!(
    pub(super) USAGE = "ERR ed map takes add, set <row> <control|min|max|input|echo> <value>, rm <row> <input> <addr>, pick <name|none>, keep <on|off>, save [<name>] or rename <name>\n"
);
lit!(
    ADD_USAGE = "ERR ed map add takes CC<n>, CC14:<msb>, NRPN:<n> or PRESS, a kind it reads, an address and maybe <min> <max> 0-255\n"
);
lit!(NAME_USAGE = "ERR ed map takes a name of A-Z a-z 0-9 - and _ for a space, 1-16\n");
lit!(HAS_NO = "ERR ed map has no ");
lit!(RM_HEAD = "ERR ed map rm ");
lit!(NOT_THAT = " is not that row: ed since\n");
lit!(CANT_BIND = "ERR ed map can't bind ");
lit!(FULL = "ERR ed map add MAP FULL\n");
lit!(SET_HEAD = "ERR ed map set ");
lit!(FIXED = " has a fixed control\n");
lit!(NO_CONTROL = " can't take control ");
lit!(NO_KIND = " can't read ");
lit!(NO_ECHO = " echoes nothing: SYSEX\n");
lit!(BUSY = "ERR ed map CARD BUSY: a map job waits\n");
lit!(NOT_LISTED = "ERR ed map pick has no such map: ed maps\n");
lit!(NO_PICK = "ERR ed map has no map picked: ed map save <name>\n");
lit!(
    pub(super) LEARN_USAGE = "ERR ed learn takes <addr> or off\n"
);
lit!(LEARN_HAS_NO = "ERR ed learn has no ");
lit!(LEARN_HEAD = "ERR ed learn ");
lit!(NO_PAGE = " is no Part page's cell\n");
lit!(NOT_MAPPABLE = " is not mappable\n");
lit!(LEARN_POINTING = "ERR ed learn: the box is pointing (MIDI MAP)\n");
