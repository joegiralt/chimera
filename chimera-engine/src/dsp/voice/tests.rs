// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::dsp::modal::SymPool;

/// Spec § 3: a fresh note starts without a ramp, even on a voice
/// whose engine went quiet on its own (inactive, never reset).
#[test]
fn a_note_after_silence_starts_without_a_ramp() {
    crate::bank2::DOOR_CELL.open_host_if_linked();
    let p = ParamSnapshot::default();
    let mut pool = SymPool::boxed();
    let none = crate::source_table::GateView::empty();
    let ctx = &mut EngineCtx {
        sym: &mut pool,
        streams: None,
        src: &none,
        part: crate::project::PartId::ALL[0],
        tune: 0.0,
    };
    let mut v = Voice::new(chimera_hal::SAMPLE_RATE);
    v.note_on(MidiNote::A4, Velocity::DEFAULT, &p, None, ctx);
    let mut b = [0.0f32; BLOCK_SIZE];
    v.render(&mut b, &p, &ModState::new(), ctx);
    assert!(v.filter.last_g().is_some());
    v.active = false; // its engine went quiet
    v.note_on(MidiNote::A4, Velocity::DEFAULT, &p, None, ctx);
    assert!(v.filter.last_g().is_none());
    // A retrigger of a sounding voice keeps it.
    v.render(&mut b, &p, &ModState::new(), ctx);
    v.note_on(MidiNote::A4, Velocity::DEFAULT, &p, None, ctx);
    assert!(v.filter.last_g().is_some());
}
