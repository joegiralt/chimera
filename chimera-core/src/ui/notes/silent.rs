// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Why a Part is quiet, said on screen: a LEVEL an expression plays down
//! (private #945). Bank 2's with `ui::notes` (its glob), its words named
//! statics.

use core::fmt::Write;

use crate::preset::Part;
use crate::project::Line;
use crate::ui::fmt::FmtBuf;

static EXPRESSION_BYTES: [u8; 11] = *b"EXPRESSION ";
static CONTROL_BYTES: [u8; 8] = *b" (CC 11)";
static EXPRESSION: &str = text(&EXPRESSION_BYTES);
static CONTROL: &str = text(&CONTROL_BYTES);

/// `bytes`' words; all are UTF-8.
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
