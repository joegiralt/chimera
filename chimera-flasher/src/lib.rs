// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bank 1's self-update flasher (ADR 0344), pure: the card read over a
//! byte bus (`sd`), the timing every wait goes through (`clock`), and the
//! run itself (`run`): a dry read of the whole image before any erase,
//! sector 1 erased first, the vector table programmed last. The register
//! shell (`main.rs`, feature `image`) only moves bytes and bits.
#![no_std]
// The M7's stack (chimera#3, thresholds in clippy.toml): no big local
// array, no big value copied into a call, no small one behind a pointer;
// tests run on the host.
#![cfg_attr(
    not(test),
    deny(
        clippy::large_stack_arrays,
        clippy::large_types_passed_by_value,
        clippy::trivially_copy_pass_by_ref
    )
)]

pub mod clock;
pub mod run;
pub mod screen;
pub mod sd;

pub use clock::{Clock, Deadline};
pub use run::{Bar, Card, CardError, Flash, FlashPoll, Io, Marks, Outcome, PerMille, run};
