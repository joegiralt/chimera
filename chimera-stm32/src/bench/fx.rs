// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Label and per-block FX setup of each FX row. Every row runs the same
/// noise through `mix_parts`, six Parts written, no voices. MIX is the mix
/// and the output limiter, the others their effect over it; against ADR
/// 0031's readings (MIX 148, DELAY 183, before the limiter and MECHANICS),
/// MIX − 148 is the limiter and DELAY − 183 is MECHANICS.
pub(super) type FxRow = (&'static str, fn(&mut AudioShared, u32));
#[unsafe(link_section = ".bank2.rodata.bench")]
pub(super) static FX: [FxRow; FX_ROWS] = [
    ("MIX", |_, _| {}),
    ("CHORUS", |s, _| worst_chorus(s)),
    ("DELAY", |s, _| worst_delay(s)),
    ("REV QUAD", worst_reverb),
    #[cfg(feature = "master-tape")]
    ("REEL", |s, _| worst_tape(s)),
    ("COMP", |s, _| worst_comp(s)),
    // Delay TYPE GRAIN (ADR 0202, private #746): all eight grains, PITCH +12;
    // then TYPE flipped every 16 blocks, so its 20 ms crossfade always
    // runs. BUS GRAIN − BUS is what `GRAIN_COST` bills over the bus.
    ("DLY GRAIN", |s, _| worst_grain(s)),
    ("DLY XF", grain_switch),
    ("BUS", worst_bus),
    ("BUS GRAIN", |s, b| {
        worst_bus(s, b);
        worst_grain(s);
    }),
];

/// The REVERB screen's rows, each timed as an FX row is, less MIX.
pub(super) const REV_ROWS: usize = 7;
#[unsafe(link_section = ".bank2.rodata.bench")]
pub(super) static REV: [FxRow; REV_ROWS] = [
    ("REV QUAD", worst_reverb),
    ("REV QUAD S", smear_reverb),
    ("REV GATE", |s, b| worst_burst(s, b, ReverbType::Gate)),
    ("REV RVRS", |s, b| worst_burst(s, b, ReverbType::Reverse)),
    ("REV ROOM", |s, b| worst_loop(s, b, ReverbType::Room)),
    ("REV HALL", |s, b| worst_loop(s, b, ReverbType::Hall)),
    ("REV BLOOM", |s, b| worst_loop(s, b, ReverbType::Bloom)),
];

/// The STRESS rows' blocks: 10 s, past NEW's four bars at its BPM.
pub(super) const STRESS_BLOCKS: u32 = 7_500;

/// REV SWITCH MAX's blocks, and a switch every `SWITCH_EVERY` of them:
/// FADE OUT, CLEAR, the refill after it and FADE IN all land inside.
pub(super) const SWITCH_BLOCKS: u32 = 2_000;
pub(super) const SWITCH_EVERY: u32 = 40;

/// Every effect at its worst: the BUS row's.
pub(super) fn worst_bus(s: &mut AudioShared, b: u32) {
    worst_chorus(s);
    worst_delay(s);
    worst_reverb(s, b);
    #[cfg(feature = "master-tape")]
    worst_tape(s);
    worst_comp(s);
}

/// `worst_bus` with SIZE still, so the ring may sleep (ADR 0261's readings).
pub(super) fn worst_steady(s: &mut AudioShared, _: u32) {
    worst_chorus(s);
    worst_delay(s);
    worst_reverb(s, 0);
    worst_comp(s);
}

/// `worst_steady` with REV SEND 0, so the delay awake leaves the reverb be.
#[cfg(feature = "bench-stress")]
pub(super) fn worst_dry_delay(s: &mut AudioShared, b: u32) {
    worst_steady(s, b);
    s.fx.delay.rev_send = SendLevel::OFF;
}

/// `worst_steady` fed for `TAIL_FED` blocks, then ringing out at DAMP
/// `STEP` / 128 (ADR 0361's TAIL rows).
#[cfg(feature = "bench-stress")]
pub(super) fn tail<const STEP: u8>(shared: &mut AudioShared, block: u32) {
    tail_beside::<STEP, 0>(shared, block);
}

/// `tail`, with the effects in `KEEP` (bit 1 the chorus, 2 the delay) still
/// fed after it, REV SEND 0: the reverb rests after its tail beside them
/// (ADR 0367's TAIL CHO, DLY and CD rows).
#[cfg(feature = "bench-stress")]
pub(super) fn tail_beside<const STEP: u8, const KEEP: u8>(shared: &mut AudioShared, block: u32) {
    worst_steady(shared, block);
    (shared.fx.reverb.time, shared.fx.reverb.damping) = (0.5, f32::from(STEP) / 128.0);
    let fed = block < TAIL_FED;
    if !fed && KEEP != 0 {
        shared.fx.delay.rev_send = SendLevel::OFF;
    }
    let sends = core::array::from_fn(|fx| {
        let kept = KEEP & (1 << fx) != 0;
        SendLevel::new(if fed || kept { 0.5 } else { 0.0 })
    });
    for part in shared.parts.iter_mut() {
        part.params.out.sends = sends;
    }
}

/// The delay at its worst under TYPE GRAIN: SIZE and DENSITY 1 (every
/// grain playing), PITCH +12, TEXTURE ½.
pub(super) fn worst_grain(s: &mut AudioShared) {
    worst_delay(s);
    s.fx.delay.more[..5].copy_from_slice(&[1.0, 1.0, 1.0, 12.0, 0.5]);
}

/// `worst_grain`, TYPE TAPE and GRAIN in turn every 16 blocks.
pub(super) fn grain_switch(s: &mut AudioShared, b: u32) {
    worst_grain(s);
    s.fx.delay.more[0] = ((b / 16) % 2) as f32;
}

pub(super) fn worst_chorus(s: &mut AudioShared) {
    let c = &mut s.fx.chorus;
    (c.mode, c.rate, c.depth, c.mix) = (3, 1.0, 1.0, 0.5);
}

/// REV SEND costs only with the reverb on: the BUS row pays it.
pub(super) fn worst_delay(s: &mut AudioShared) {
    let d = &mut s.fx.delay;
    (d.time_ms, d.wow_flutter, d.saturation, d.mix, d.rev_send) =
        (500.0, 1.0, 1.0, 0.5, SendLevel::FULL);
}

/// The ring at its costliest: longest TIME and SIZE, with a SIZE
/// crossfade always running (steps 31 and 30 in turn), SMEAR off.
pub(super) fn worst_reverb(s: &mut AudioShared, block: u32) {
    let r = &mut s.fx.reverb;
    let size = [1.0, 30.0 / 31.0][block as usize % 2];
    (r.time, r.size, r.damping, r.mix, r.smear) = (1.0, size, 0.5, 0.5, 0.0);
}

/// QUAD's SMEAR path: SMEAR 1 and RATE 1 with SIZE still, so the four
/// stage delays read moving pairs every block (reverb TYPEs spec § Bench
/// rows: gate ≤ REV QUAD).
pub(super) fn smear_reverb(s: &mut AudioShared, _block: u32) {
    let r = &mut s.fx.reverb;
    (r.time, r.size, r.damping, r.mix, r.smear, r.rate) = (1.0, 1.0, 0.5, 0.5, 1.0, 1.0);
}

/// GATE or REVERSE at its worst (reverb TYPEs spec § Bench rows): LENGTH
/// and PRE-DLY (ONSET) between their ends every block, so every read
/// always crossfades (a PRE-DLY change is one window of all); DENSITY,
/// TAIL or REGEN, and SMEAR at 1. Both TYPEs run both paths.
pub(super) fn worst_burst(s: &mut AudioShared, block: u32, kind: ReverbType) {
    let r = &mut s.fx.reverb;
    let size = [0.0, 1.0][block as usize % 2];
    (
        r.kind, r.size, r.predelay, r.time, r.diffuse, r.smear, r.rate, r.mix,
    ) = (kind, size, size, 1.0, 1.0, 1.0, 1.0, 0.5);
}

/// ROOM, HALL or BLOOM at its worst (reverb TYPEs spec § Bench rows): SIZE
/// (BLOOM's SWELL) and PRE-DLY between their ends every block, so a
/// crossfade always runs (HALL's SIZE 0 is its plate corner, whose zone
/// moves PRE-DLY too); DECAY, DIFFUSE, SMEAR and RATE at 1.
pub(super) fn worst_loop(s: &mut AudioShared, block: u32, kind: ReverbType) {
    let r = &mut s.fx.reverb;
    let size = [0.0, 1.0][block as usize % 2];
    (
        r.kind, r.size, r.predelay, r.time, r.diffuse, r.smear, r.rate, r.mix,
    ) = (kind, size, size, 1.0, 1.0, 1.0, 1.0, 0.5);
}

/// Full DRIVE and WOW (its interpolated, most expensive tap), full MIX:
/// fully engaged and steady once warm, never fading.
#[cfg(feature = "master-tape")]
pub(super) fn worst_tape(s: &mut AudioShared) {
    let t = &mut s.fx.tape;
    (t.drive, t.tone, t.wow, t.mix) = (1.0, 0.5, 1.0, 1.0);
}

/// −40 dB threshold at 20:1 (the noise is always over it), the fastest
/// timing, 12 dB of makeup, full MIX: fully in and compressing, on all
/// three DAC pairs (`MasterComp::process` always runs every pair).
pub(super) fn worst_comp(s: &mut AudioShared) {
    let c = &mut s.fx.comp;
    (c.thresh, c.ratio, c.attack, c.release, c.makeup, c.mix) =
        (0.0, Ratio::ALL[7], 0.0, 0.0, 0.5, 1.0);
}
