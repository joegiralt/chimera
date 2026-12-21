// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM's throwaway host prototype (chimera#76, the design in
//! docs/superpowers/specs/2026-12-17-prism-design.md): four cheap tones a
//! note, rendered for the owner's ear. No firmware code.

pub mod tone;

#[cfg(test)]
mod tone_test;
pub mod recipe;

#[cfg(test)]
mod recipe_test;
pub mod patch;
pub mod sounds;

#[cfg(test)]
mod patch_test;
