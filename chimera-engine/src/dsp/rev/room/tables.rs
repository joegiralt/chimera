// ROOM, BLOOM and LOOP start from delay and coefficient values derived from
// thement/midiverb_emulator (GPL-3.0). The parameterizable engine built
// around them is original to Chimera.
// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::f32::consts::LOG2_E;

use crate::dsp::algo::math::exp2;
use crate::dsp::clampf;

use super::super::parts::{lg2, one_pole};

/// The ring rate the lengths are laid out at.
pub(super) const FS: f32 = crate::dsp::halfband::RING_HZ;
/// Ring samples a millisecond.
pub const PER_MS: f32 = FS / 1000.0;

// ADR 0095's tables, ms: values derived from thement/midiverb_emulator
// (GPL-3.0). Only these tables carry them; the engine around them is
// original to Chimera.

/// TONE's input one-pole coefficient at `tone_hz`: a one-pole at the
/// cutoff, opened toward a bypass over `TONE_RAMP_HZ`..`TONE_OPEN_HZ`.
pub fn tone_coef(tone_hz: f32) -> f32 {
    let open = clampf(
        (tone_hz - TONE_RAMP_HZ) * (1.0 / (TONE_OPEN_HZ - TONE_RAMP_HZ)),
        0.0,
        1.0,
    );
    let a = one_pole(tone_hz, FS);
    a + open * (1.0 - a)
}

/// The cutoff TONE's filter has at `tone_hz`: `tone_hz` under the ramp,
/// higher inside it, as the filter opens (what its cell reads).
pub fn tone_shown_hz(tone_hz: f32) -> f32 {
    let a = tone_coef(tone_hz);
    -lg2(1.0 - a) * (FS / (LOG2_E * core::f32::consts::TAU))
}

/// The diffuser's five allpasses, fixed.
pub const DIFFUSER_MS: [f32; 5] = [0.81, 1.92, 3.59, 4.91, 6.24];
/// Each loop's (A–D) two stage delays at SIZE 1.
pub const DELAY_MS: [[f32; 2]; 4] = [[37.1, 57.5], [59.4, 42.3], [52.7, 41.9], [41.5, 43.6]];
/// Each loop's two stage allpasses, fixed.
pub const AP_MS: [[f32; 2]; 4] = [[29.0, 13.3], [28.9, 18.4], [30.4, 16.3], [27.1, 14.2]];
/// The taps at SIZE 1, L then R; tap j reads stage line j (A1, A2, B1,
/// B2, C1, C2, D1, D2). R's first stays put at every SIZE.
pub const TAP_MS: [[f32; 8]; 2] = [
    [5.5, 5.6, 36.7, 11.8, 24.1, 8.9, 18.0, 38.1],
    [0.51, 31.4, 10.8, 20.4, 15.8, 21.3, 30.9, 9.1],
];
/// The diffuser's g.
pub const DIFFUSER_G: f32 = 0.75;
/// Each tap's weight.
pub const TAP_W: f32 = 0.75;
// End of ADR 0095's tables.

/// SIZE's k at 0; 1 at SIZE 1.
pub const K_MIN: f32 = 0.4;
/// PRE-DLY's longest, ms.
pub const PRE_MS: f32 = 50.0;
/// The smeared stage allpass of each loop: A2, B1, C2, D1.
pub const SMEARED: [usize; 4] = [1, 0, 1, 0];

/// `ms` at 24 kHz, to the nearest sample.
pub const fn samples(ms: f32) -> usize {
    (ms * PER_MS + 0.5) as usize
}

const fn map5(ms: [f32; 5]) -> [usize; 5] {
    let mut o = [0; 5];
    let mut j = 0;
    while j < 5 {
        o[j] = samples(ms[j]);
        j += 1;
    }
    o
}

const fn map42(ms: [[f32; 2]; 4]) -> [[usize; 2]; 4] {
    let mut o = [[0; 2]; 4];
    let mut l = 0;
    while l < 4 {
        o[l] = [samples(ms[l][0]), samples(ms[l][1])];
        l += 1;
    }
    o
}

pub const DIFFUSER: [usize; 5] = map5(DIFFUSER_MS);
pub const DELAY: [[usize; 2]; 4] = map42(DELAY_MS);
pub const AP: [[usize; 2]; 4] = map42(AP_MS);
pub const PRE: usize = samples(PRE_MS);
/// R's first tap, ring samples: fixed.
pub const TAP_FIXED: u16 = samples(TAP_MS[1][0]) as u16;

/// The stage delays at `k`, ring samples: each table length × k, to the
/// nearest sample.
pub fn delays_at(k: f32) -> [[u16; 2]; 4] {
    DELAY_MS.map(|l| l.map(|ms| (ms * PER_MS * k + 0.5) as u16))
}

/// Tap `j` of `side` with its line at `d` ring samples: the tap's SIZE-1
/// offset scaled as its line is, to the nearest sample; R's first fixed.
#[inline(always)]
pub fn tap_at(side: usize, j: usize, d: u16) -> u16 {
    if side == 1 && j == 0 {
        TAP_FIXED
    } else {
        (TAP_MS[side][j] / DELAY_MS[j / 2][j % 2] * d as f32 + 0.5) as u16
    }
}

/// Every tap at the lines' lengths `d`, [side][j].
pub fn taps_at(d: &[[u16; 2]; 4]) -> [[u16; 8]; 2] {
    core::array::from_fn(|side| core::array::from_fn(|j| tap_at(side, j, d[j / 2][j % 2])))
}

/// LOOPS's reflection at `theta_deg`: (cos θ, sin θ), by their series in
/// f32 (to θ¹⁴, exact to a few ulps over 0–90°), scaled so c² + s² is 1
/// to the rounding: the reflection then keeps its energy.
pub fn coupling(theta_deg: f32) -> (f32, f32) {
    let t = clampf(theta_deg, 0.0, 90.0).to_radians();
    let x = t * t;
    let s = t
        * (1.0
            + x / -6.0
                * (1.0
                    + x / -20.0
                        * (1.0
                            + x / -42.0
                                * (1.0 + x / -72.0 * (1.0 + x / -110.0 * (1.0 + x / -156.0))))));
    let c = 1.0
        + x / -2.0
            * (1.0
                + x / -12.0
                    * (1.0
                        + x / -30.0
                            * (1.0
                                + x / -56.0
                                    * (1.0
                                        + x / -90.0 * (1.0 + x / -132.0 * (1.0 + x / -182.0))))));
    let n = 1.0 / libm::sqrtf(c * c + s * s);
    (c * n, s * n)
}

/// A pair's re-entries from its loop outputs (a, b): the Householder
/// reflection [[c, s], [s, −c]]. The engine and its tests share it.
#[inline(always)]
pub fn reflect(c: f32, s: f32, a: f32, b: f32) -> (f32, f32) {
    (c * a + s * b, s * a - c * b)
}

/// Loop A's stage allpasses and stage delays at SIZE 1, ms: SIZE's k
/// from its round trip.
pub const A_AP_MS: f32 = AP_MS[0][0] + AP_MS[0][1];
pub const A_DELAY_MS: f32 = DELAY_MS[0][0] + DELAY_MS[0][1];

/// DAMP at its top: the dampers open.
pub const DAMP_OPEN_HZ: f32 = crate::dsp::reverb::ROOM.damp_hz.lo;
/// TONE at its top: the input filter open (ADR 0095, GRAIN's refit).
pub const TONE_OPEN_HZ: f32 = crate::dsp::reverb::ROOM.tone_hz.lo;
/// Where TONE starts to open it: the knob's last 5 %, so the fit, and a
/// hand, find every brightness between (no cliff, as DAMP's top has). The
/// presets were fitted with this value; it is TONE's law at 0.05 within
/// a hertz.
pub const TONE_RAMP_HZ: f32 = 9_330.0;
const _: () = assert!({
    let r = crate::dsp::reverb::ROOM.tone_hz;
    let at = r.lo * exp2(0.05 * r.log2_ratio);
    TONE_RAMP_HZ < TONE_OPEN_HZ && at - TONE_RAMP_HZ < 1.0 && TONE_RAMP_HZ - at < 1.0
});

/// SMEAR's cap, a share of the loop (ADR 0121).
pub(super) const SMEAR_CAP: f32 = crate::dsp::reverb::ROOM.smear_cap;
