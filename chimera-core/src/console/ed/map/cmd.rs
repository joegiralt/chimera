// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt::{self, Write};

use super::super::EdAddr;
use super::super::lit::uint;
use super::super::project::EdName;
use super::words::{Control, InputTok, MapKind, num};
use super::{
    ADD, ADD_USAGE, CONTROL, CtlNo, ECHO, INPUT, KEEP, MAX, MIN, NAME_USAGE, NONE, OFF, ON, PICK,
    Place, RENAME, RM, RowIx, SAVE, SET, USAGE,
};
use crate::console::Words;
use crate::midi_map::ctl::MAP_ROWS;
use crate::midi_map::{Feedback, Input, MAP_LEN, Span};

/// A row of the followed Part's: its Sound's own (`S<i>`) or its
/// controller map's (`M<i>`), `i` from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdRow {
    Sound(RowIx),
    Map(RowIx),
}

impl EdRow {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.row_parse"))]
    fn parse(w: &[u8]) -> Option<EdRow> {
        let (&head, n) = w.split_first()?;
        let i = usize::try_from(num(n)?).ok()?.checked_sub(1)?;
        // A Sound holds 16 rows, a controller map 90 (ADR 0323).
        let (row, most): (fn(RowIx) -> EdRow, usize) = match head {
            b'S' => (EdRow::Sound, MAP_LEN),
            b'M' => (EdRow::Map, MAP_ROWS),
            _ => return None,
        };
        Some(row(RowIx(
            u8::try_from(i).ok().filter(|&i| usize::from(i) < most)?,
        )))
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.row_write"))]
    pub(super) fn write(self, w: &mut dyn Write) -> fmt::Result {
        let (head, RowIx(i)) = match self {
            EdRow::Sound(i) => ('S', i),
            EdRow::Map(i) => ('M', i),
        };
        w.write_char(head)?;
        uint(w, u32::from(i) + 1)
    }
}

#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.place"))]
fn place(w: &[u8]) -> Option<Place> {
    u8::try_from(num(w)?).ok().map(Place)
}

/// What `ed map set` changes: MIDI MAP's B (the control), C and D (the
/// span), E (the input's kind), F (the echo).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapField {
    Control(CtlNo),
    Min(Place),
    Max(Place),
    Kind(MapKind),
    Echo(Feedback),
}

impl MapField {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.field_parse"))]
    fn parse(f: &[u8], v: &[u8]) -> Option<MapField> {
        if f == CONTROL.bytes() {
            let n = u8::try_from(num(v)?).ok().filter(|&n| n <= 127)?;
            Some(MapField::Control(CtlNo(n)))
        } else if f == MIN.bytes() {
            place(v).map(MapField::Min)
        } else if f == MAX.bytes() {
            place(v).map(MapField::Max)
        } else if f == INPUT.bytes() {
            MapKind::parse(v).map(MapField::Kind)
        } else if f == ECHO.bytes() {
            feedback(v).map(MapField::Echo)
        } else {
            None
        }
    }
}

#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.feedback"))]
fn feedback(w: &[u8]) -> Option<Feedback> {
    if w == ON.bytes() {
        Some(Feedback::Value)
    } else if w == OFF.bytes() {
        Some(Feedback::Off)
    } else {
        None
    }
}

/// KEEP MAP (ADR 0253), as `ed map keep` sets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepMap {
    On,
    Off,
}

/// One `ed map` command, typed at the boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapCmd {
    /// A Sound row, as learn writes it, its span given.
    Add {
        input: Input,
        target: EdAddr,
        span: Span,
    },
    Set {
        row: EdRow,
        field: MapField,
    },
    /// Witnessed by the row's input and target as `since` said them.
    Rm {
        row: EdRow,
        input: InputTok,
        target: EdAddr,
    },
    /// A map on the card, or none.
    Pick(Option<EdName>),
    Keep(KeepMap),
    /// The Part's rows into the picked map, or into map `name`.
    Save(Option<EdName>),
    Rename(EdName),
}

/// Why a line is no `ed map` command: each its own `ERR`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapRefusal {
    Usage,
    /// `add` with no input, a kind it can't read, no target or a bad span.
    Add,
    /// A name NAMING couldn't type.
    Name,
}

impl MapRefusal {
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.map.refusal_write")
    )]
    pub fn write(self, w: &mut dyn Write) -> fmt::Result {
        w.write_str(match self {
            MapRefusal::Usage => USAGE.get(),
            MapRefusal::Add => ADD_USAGE.get(),
            MapRefusal::Name => NAME_USAGE.get(),
        })
    }
}

impl MapCmd {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.parse"))]
    pub fn parse(mut words: Words<'_>) -> Result<MapCmd, MapRefusal> {
        let sub = words.next().ok_or(MapRefusal::Usage)?;
        let is = |name: &[u8]| sub.eq_ignore_ascii_case(name);
        let name = |w: Option<&[u8]>| -> Result<EdName, MapRefusal> {
            EdName::parse(w.ok_or(MapRefusal::Usage)?).ok_or(MapRefusal::Name)
        };
        let cmd = if is(ADD.bytes()) {
            return MapCmd::parse_add(words).ok_or(MapRefusal::Add);
        } else if is(SET.bytes()) {
            let row = words.next().and_then(EdRow::parse);
            let f = words.next();
            let v = words.next();
            match (row, f, v) {
                (Some(row), Some(f), Some(v)) => MapCmd::Set {
                    row,
                    field: MapField::parse(f, v).ok_or(MapRefusal::Usage)?,
                },
                (Some(_) | None, Some(_) | None, Some(_) | None) => {
                    return Err(MapRefusal::Usage);
                }
            }
        } else if is(RM.bytes()) {
            let row = words.next().and_then(EdRow::parse);
            let input = words.next().and_then(InputTok::parse);
            let target = words.next().and_then(EdAddr::parse);
            match (row, input, target) {
                (Some(row), Some(input), Some(target)) => MapCmd::Rm { row, input, target },
                (Some(_) | None, Some(_) | None, Some(_) | None) => {
                    return Err(MapRefusal::Usage);
                }
            }
        } else if is(PICK.bytes()) {
            match words.next() {
                Some(w) if w == NONE.bytes() => MapCmd::Pick(None),
                w => MapCmd::Pick(Some(name(w)?)),
            }
        } else if is(KEEP.bytes()) {
            match feedback(words.next().ok_or(MapRefusal::Usage)?) {
                Some(Feedback::Value) => MapCmd::Keep(KeepMap::On),
                Some(Feedback::Off) => MapCmd::Keep(KeepMap::Off),
                None => return Err(MapRefusal::Usage),
            }
        } else if is(SAVE.bytes()) {
            match words.next() {
                None => MapCmd::Save(None),
                w => MapCmd::Save(Some(name(w)?)),
            }
        } else if is(RENAME.bytes()) {
            MapCmd::Rename(name(words.next())?)
        } else {
            return Err(MapRefusal::Usage);
        };
        match words.next() {
            None => Ok(cmd),
            Some(_) => Err(MapRefusal::Usage),
        }
    }

    /// `<input> <kind> <addr> [<min> <max>]`: the input and kind one typed
    /// `Input`, so an illegal pair is no command.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.parse_add"))]
    fn parse_add(mut words: Words<'_>) -> Option<MapCmd> {
        let c = Control::parse(words.next()?)?;
        let input = c.input(MapKind::parse(words.next()?)?)?;
        let target = EdAddr::parse(words.next()?)?;
        let span = match (words.next(), words.next(), words.next()) {
            (None, None, None) => Span::FULL,
            (Some(lo), Some(hi), None) => Span {
                min: place(lo)?.0,
                max: place(hi)?.0,
            },
            (Some(_) | None, Some(_) | None, Some(_) | None) => return None,
        };
        Some(MapCmd::Add {
            input,
            target,
            span,
        })
    }
}

/// `ed learn <addr>` or `ed learn off`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LearnCmd {
    At(EdAddr),
    Off,
}

impl LearnCmd {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.learn_parse"))]
    pub fn parse(mut words: Words<'_>) -> Option<LearnCmd> {
        let w = words.next()?;
        let c = match w == OFF.bytes() {
            true => LearnCmd::Off,
            false => LearnCmd::At(EdAddr::parse(w)?),
        };
        words.next().is_none().then_some(c)
    }
}
