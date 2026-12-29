// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! CC 73/72's cell for every engine, by `EngineType` (DRUM and PRISM
//! past the table's old four rows).

use chimera_engine::addr::{BlockRef, Tone};
use chimera_engine::dsp::prism::params::ToneParams;
use chimera_engine::midi_map::builtin::shift_target;
use chimera_engine::params::EngineType;

#[test]
fn drum_has_no_shift_and_prism_shifts_tone_a() {
    assert_eq!(shift_target(EngineType::Drum, 0), None, "DRUM 73");
    assert_eq!(shift_target(EngineType::Drum, 1), None, "DRUM 72");
    let attack = shift_target(EngineType::Prism, 0).expect("PRISM 73");
    let release = shift_target(EngineType::Prism, 1).expect("PRISM 72");
    assert_eq!(attack.block, BlockRef::PrismTone(Tone::A), "73 on A");
    assert_eq!(attack.param, ToneParams::A_ATK, "73 A.ATK");
    assert_eq!(release.param, ToneParams::A_REL, "72 A.REL");
}
