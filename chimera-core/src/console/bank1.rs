// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `bank1`'s bank-1 side (ADR 0344): the answer the board's door
//! (`selfupdate`, bank 2) made of its words (an `EdLine`, unread here),
//! with the flasher's plan when it is to run. The parse, the checks and the
//! words of every answer are bank 2's.

use chimera_image::Version;
use chimera_image::flasher::Plan;

/// An answer's room, its newline included: the gate's usage refusal, the
/// longest, is asserted to fit (`selfupdate`).
pub const BANK1_ANSWER_MAX: usize = 96;

/// `bank1`'s whole answer, `OK` or `ERR` and its newline, the plan the
/// flasher runs once it is out, and the install screen's version. Bank 2
/// writes the text through `fmt::Write`: the impl is bank 1's, as a `dyn`
/// table in bank 1's rodata must point at bank 1's code (ADR 0251).
#[derive(Clone, Copy, Debug)]
pub struct Bank1Answer {
    pub text: [u8; BANK1_ANSWER_MAX],
    pub len: u8,
    pub plan: Option<Plan>,
    pub title: Option<Version>,
}

impl core::fmt::Write for Bank1Answer {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let at = usize::from(self.len);
        let room = self
            .text
            .get_mut(at..at + text.len())
            .ok_or(core::fmt::Error)?;
        room.copy_from_slice(text.as_bytes());
        self.len += text.len() as u8;
        Ok(())
    }
}
