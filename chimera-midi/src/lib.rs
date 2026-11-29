// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! MIDI vocabulary and pure decisions: no hardware, no allocation.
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
#![forbid(unsafe_code)]

pub mod ctl;
pub mod law;
pub mod learn;
pub mod out;
pub mod rel;
pub mod sense;
pub mod stream;
pub mod sxmap;
pub mod sysex;
pub mod take;
pub mod uac;
pub mod uac_link;
pub mod uac_out;
pub mod usb;
pub mod usb_class;
pub mod usb_config;
pub mod value;
