// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM's pool counted in tones, for MAX VOICES' band (`N OF M
//! TONES`): the notes admission fits on its own arithmetic, times the
//! tones each sounds. Bank 2's: only the UI reads it.

use crate::dsp::voice::Voice;
use crate::hw::{Cost, SampleBudget};
use crate::modulation::ModState;
use crate::params::ParamSnapshot;

/// The tones `params`' notes can sound at once under `budget`, at most
/// `max_voices` notes: the notes admission fits beside `reserve` (the
/// audio's `Instrument::reserve`), each at its bill, times the tones
/// that are on.
#[inline(never)]
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_prism.pool.tone_pool")
)]
pub fn tone_pool(
    params: &ParamSnapshot,
    mods: &ModState,
    (budget, reserve): (SampleBudget, Cost),
    max_voices: u8,
) -> u16 {
    let room = budget.as_cost().0.saturating_sub(reserve.0);
    let note = Voice::cost(params, mods).0.max(1);
    let notes = u16::try_from(room / note)
        .unwrap_or(u16::MAX)
        .min(u16::from(max_voices));
    let tones = params.prism().tones.iter().filter(|tone| tone.on).count();
    notes.saturating_mul(u16::try_from(tones).unwrap_or(0))
}
