// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The UI and the console, built for size (ADR 0108), over
//! `chimera-engine`, whose modules are re-exported here under their own
//! names: `chimera_core::dsp` is `chimera_engine::dsp`.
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
#![feature(optimize_attribute)]

#[cfg(all(feature = "test-support", target_os = "none"))]
compile_error!("test-support is for host tests: it forges confirmations and fresh files");

pub use chimera_engine::{MidiChannel, MidiNote, Velocity};

#[cfg(feature = "probe")]
pub use chimera_engine::probe;
pub use chimera_engine::{
    addr, audio_out, block, board, boot, budget, clock_plan, comp_key, dsp, factory, hw, import,
    in_place, instrument, lfo_glyph, meter, midi_in, midi_map, mod_path, modulation, mpe, name,
    note_queue, nrpn, orbit, out_ring, params, part, part_eq, part_peaks, perf, played, preset,
    project, randomize, reset, scala_name, scope, source_table, stereo, storage, stream, sym_alloc,
    taps, tracked, triple, tuning, voice_alloc, voice_limit,
};

// The engine's TAPE (`bank2` brings it) with the UI that loads its sources,
// or neither: the engine alone plays nothing but SOURCE MISSING.
const _: () = assert!(
    cfg!(feature = "tape") == chimera_engine::stream::STREAMS,
    "chimera-engine/tape needs chimera-core/tape"
);

pub mod bank2;
pub mod console;
pub mod errand;
pub mod ui;
