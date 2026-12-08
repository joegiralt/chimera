// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The quiet bed the drum listening renders play over (ADR 0382): C minor
//! on VA INIT, mid register, its filter part closed, its Part about −18
//! LUFS alone with no limiting (`drum_bed_ab_test` measures it).
//! chimera-desktop's renders take this file by `#[path]`.

/// C4, Eb4, G4.
pub const BED: [u8; 3] = [60, 63, 67];
pub const BED_VEL: u8 = 90;
/// VA INIT's filter cutoff under the bed.
pub const BED_CUTOFF_HZ: f32 = 1200.0;
/// The bed Part's level for about −18 LUFS alone.
pub const BED_PART_LEVEL: f32 = 0.348;
