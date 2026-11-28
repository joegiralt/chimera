// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bank 1's self-update flasher (ADR 0344), pure: the card read over a
//! byte bus (`sd`), the timing every wait goes through (`clock`), and the
//! run itself (`run`): a dry read of the whole image before any erase,
//! sector 1 erased first, the vector table programmed last. The register
//! shell (`main.rs`, feature `image`) only moves bytes and bits.
#![no_std]

pub mod clock;
pub mod run;
pub mod screen;
pub mod sd;

pub use clock::{Clock, Deadline};
pub use run::{Bar, Card, CardError, Flash, FlashPoll, Io, Marks, Outcome, PerMille, run};
