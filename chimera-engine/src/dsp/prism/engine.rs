// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM's engine, as a voice holds it. Silent for now: its tones play
//! from the next step (PRISM plan Task 6); the slot is here so a PRISM
//! Sound's voice holds a PRISM slot.

use core::mem::MaybeUninit;

use crate::hw::BLOCK_SIZE;

#[derive(Debug)]
pub struct PrismEngine {
    /// Whether a note sounds: never yet.
    active: bool,
}

impl PrismEngine {
    /// Idle, in place.
    pub fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        slot.write(Self { active: false })
    }

    pub fn render(&mut self, out: &mut [f32; BLOCK_SIZE]) {
        out.fill(0.0);
        self.active = false;
    }

    pub fn is_active(&self) -> bool {
        self.active
    }
}
