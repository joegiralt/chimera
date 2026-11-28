// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{ReverbParams, ReverbType, unit};
use crate::dsp::algo::math::log2;
use crate::dsp::clampf;
use crate::dsp::rev::parts::pow2;
use crate::dsp::rev::{bloom, room};

/// What a BURST engine plays (ADR 0095 § GATE and REVERSE, as built):
/// GATE's falling curve, PRE-DLY, five-allpass DENSITY mix and damped
/// TAIL; or REVERSE's rising ramp from ONSET, two allpasses, and the
/// undiffused end hit its REGEN feeds back. The other TYPEs read `Gate`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Burst {
    #[default]
    Gate,
    Reverse,
}

/// How DENSITY splits a burst between its dry tap sum and the diffuser.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Diffused {
    /// All through the diffuser (REVERSE, and the rows with none).
    Full,
    /// `k` × DENSITY, capped at 1 (GATE): the low end stays dry, where an
    /// allpass chain at a small g would only delay it.
    OfDensity(f32),
}

impl Diffused {
    pub(super) fn share(self, density: f32) -> f32 {
        match self {
            Diffused::Full => 1.0,
            Diffused::OfDensity(k) => clampf(k * unit(density), 0.0, 1.0),
        }
    }
}

/// How TIME maps on a row's TYPE.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TimeLaw {
    /// A LOOP TYPE's DECAY: RT60 `exp` over the range.
    Decay { rt60_s: Exp },
    /// GATE's TAIL: RT60 `exp` over the range, its gain faded in over
    /// the knob's first `fade` (TAIL 0 is exactly the fast gate).
    Tail { rt60_s: Exp, fade: f32 },
    /// REVERSE's REGEN: feedback `lin` 0 → `max`.
    Regen { max: f32 },
}

/// An `exp` law's range, `lo` and log2(`hi`/`lo`) worked out at compile
/// time: `lo·(hi/lo)^p`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exp {
    pub lo: f32,
    pub hi: f32,
    pub log2_ratio: f32,
}

impl Exp {
    pub const fn new(lo: f32, hi: f32) -> Self {
        Self {
            lo,
            hi,
            log2_ratio: log2(hi / lo),
        }
    }
}

/// Whether TONE's bottom tick is OFF: an open one-pole, `f32::INFINITY`
/// Hz, before its `exp` corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToneOff {
    Never,
    AtZero,
}

impl Ranges {
    /// TONE `p`'s corner, Hz; `f32::INFINITY` is OFF.
    pub fn tone_at(&self, p: f32) -> f32 {
        match self.tone_off {
            ToneOff::AtZero if unit(p) < TONE_OFF => f32::INFINITY,
            _ => exp_law(self.tone_hz, p),
        }
    }
}

/// TONE under this reads OFF: below one encoder tick.
pub const TONE_OFF: f32 = 0.5 / 128.0;

/// A TYPE's knob ranges (spec § Each TYPE's knobs): `exp` laws for the
/// pairs read low → high, `lin` for the rest. One law function, `knobs`,
/// reads every row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ranges {
    /// LENGTH, ms, `exp`; `lin` over the same ends when `length_lin`.
    pub length_ms: Exp,
    pub length_lin: bool,
    pub time: TimeLaw,
    /// TONE's input corner, bright → dark, Hz, `exp`.
    pub tone_hz: Exp,
    /// TONE 0 is OFF (an open one-pole), the corner past it: HALL's.
    pub tone_off: ToneOff,
    /// DENSITY's taps, `lin`.
    pub taps: (f32, f32),
    /// DIFFUSE's or DENSITY's allpass g, `lin`.
    pub diffuse_g: (f32, f32),
    /// PRE-DLY, ms, `lin`.
    pub predelay_ms: (f32, f32),
    /// SHAPE or CURVE, dB, `lin`: negative falls. ROOM's LOOPS, θ in
    /// degrees.
    pub shape_db: (f32, f32),
    pub burst: Burst,
    pub diffused: Diffused,
    /// SMEAR's depth at 1, ms, capped at `smear_cap` of the loop (the
    /// decorrelators sit in none: ∞); SMEAR scales the capped depth,
    /// `lin`. Each TYPE's pair holds a held tone within 15 cents (P95) at
    /// RATE's top (ADR 0121).
    pub smear_ms: f32,
    pub smear_cap: f32,
    /// The in-loop damper's corner, Hz, `exp` (0: none).
    pub damp_hz: Exp,
    /// RATE, Hz, `exp`: 0.1 → 2 Hz on every TYPE (ADR 0121).
    pub rate_hz: Exp,
}

/// No in-loop damper.
const NO_DAMP: Exp = Exp {
    lo: 0.0,
    hi: 0.0,
    log2_ratio: 0.0,
};

/// GATE (ADR 0095 § GATE and REVERSE, as built): PRE-DLY shifts every
/// tap; DENSITY's g and its diffused share (1.5 × DENSITY) over five
/// allpasses; DAMP is TAIL's loop one-pole.
pub const GATE: Ranges = Ranges {
    length_ms: Exp::new(40.0, 600.0),
    length_lin: false,
    time: TimeLaw::Tail {
        rt60_s: Exp::new(0.15, 0.8),
        fade: 0.05,
    },
    tone_hz: Exp::new(12_000.0, 1_000.0),
    tone_off: ToneOff::Never,
    taps: (6.0, 12.0),
    diffuse_g: (0.2, 0.8),
    predelay_ms: (0.0, 80.0),
    shape_db: (0.0, -30.0),
    burst: Burst::Gate,
    diffused: Diffused::OfDensity(1.5),
    smear_ms: 0.85,
    smear_cap: f32::INFINITY,
    damp_hz: Exp::new(12_000.0, 2_000.0),
    rate_hz: Exp::new(0.1, 2.0),
};

/// REVERSE: PRE-DLY's slot is ONSET, where the ramp starts; CURVE rises
/// 0–55 dB to the hit; DENSITY is the two allpasses' g alone; REGEN
/// feeds the hit back, flat.
pub const REVERSE: Ranges = Ranges {
    length_ms: Exp::new(150.0, 800.0),
    time: TimeLaw::Regen { max: 0.8 },
    diffuse_g: (0.0, 0.7),
    predelay_ms: (0.0, 150.0),
    shape_db: (0.0, 55.0),
    burst: Burst::Reverse,
    diffused: Diffused::Full,
    smear_ms: 2.4,
    damp_hz: NO_DAMP,
    ..GATE
};

/// ROOM (ADR 0095 § ROOM v2): SIZE is loop A's round trip, `lin` in
/// SIZE's k 0.4 → 1; DIFFUSE the stage allpasses' g (the diffuser's is
/// fixed); DAMP the loops' one-poles, 10 → 1.5 kHz; LOOPS (SHAPE's slot)
/// the pairs' θ, 0–90°.
pub const ROOM: Ranges = Ranges {
    length_ms: Exp::new(
        room::A_AP_MS + room::K_MIN * room::A_DELAY_MS,
        room::A_AP_MS + room::A_DELAY_MS,
    ),
    length_lin: true,
    time: TimeLaw::Decay {
        rt60_s: Exp::new(0.2, 2.0),
    },
    tone_hz: Exp::new(10_000.0, 2_500.0),
    tone_off: ToneOff::Never,
    taps: (0.0, 0.0),
    diffuse_g: (0.45, 0.70),
    predelay_ms: (0.0, 50.0),
    shape_db: (0.0, 90.0),
    burst: Burst::Gate,
    diffused: Diffused::Full,
    smear_ms: 1.65,
    smear_cap: 0.014,
    damp_hz: Exp::new(10_000.0, 1_500.0),
    rate_hz: Exp::new(0.1, 2.0),
};

/// BLOOM (ADR 0095 § BLOOM): SWELL is the cascade's length, `exp` over
/// × 0.5–1.2; DECAY its 1 kHz RT60; TONE both one-poles, 10 → 1.5 kHz;
/// DIFFUSE the cascade's g. It has no DAMP.
pub const BLOOM: Ranges = Ranges {
    length_ms: Exp::new(
        bloom::SWELL_LO * bloom::TOTAL_MS,
        bloom::SWELL_HI * bloom::TOTAL_MS,
    ),
    length_lin: false,
    time: TimeLaw::Decay {
        rt60_s: Exp::new(2.0, 12.0),
    },
    tone_hz: Exp::new(10_000.0, 1_500.0),
    diffuse_g: (0.45, 0.65),
    predelay_ms: (0.0, 125.0),
    shape_db: (0.0, 0.0),
    smear_ms: 0.66,
    smear_cap: 0.0012,
    damp_hz: NO_DAMP,
    rate_hz: Exp::new(0.1, 2.0),
    ..ROOM
};

/// HALL (ADR 0095 § HALL, as built): SIZE is its one loop's round trip,
/// `lin` 120 → 600 ms, the plate's 120 ms at the bottom: SIZE's bottom
/// `PLATE_ZONE` is the plate zone (`plate_pull`). DECAY to 16 s; TONE OFF
/// at 0, then 12 → 2 kHz; DIFFUSE the diffuser's and the stage allpasses'
/// g; DAMP the loop's one-pole, 14 → 1.3 kHz. SPREAD (SHAPE's slot) and
/// DENSITY are `EngineKnobs::spread` and `density`.
pub const HALL: Ranges = Ranges {
    length_ms: Exp::new(120.0, 600.0),
    length_lin: true,
    tone_hz: Exp::new(12_000.0, 2_000.0),
    tone_off: ToneOff::AtZero,
    diffuse_g: (0.3, 0.8),
    shape_db: (0.0, 0.0),
    time: TimeLaw::Decay {
        rt60_s: Exp::new(0.8, 16.0),
    },
    predelay_ms: (0.0, 125.0),
    smear_ms: 0.6,
    smear_cap: 0.0011,
    damp_hz: Exp::new(14_000.0, 1_300.0),
    rate_hz: Exp::new(0.1, 2.0),
    ..ROOM
};

/// HALL's SIZE below this is the plate zone (spec § PLATE is a zone of
/// HALL): 0.05, narrowed from 0.15 so the MidiVerb II halls that fit at
/// small SIZE play their own knobs (ADR 0095 § HALL, as built).
pub const PLATE_ZONE: f32 = 0.05;

/// Whether `p` sits in HALL's plate zone: its SIZE cell reads `PLATE`.
pub fn in_plate_zone(p: &ReverbParams) -> bool {
    p.kind == ReverbType::Hall && unit(p.size) < PLATE_ZONE
}

/// The knobs HALL plays in its plate zone, w = 1 − SIZE/0.05 (1 at SIZE
/// 0): DIFFUSE pulled up by w, TONE, PRE-DLY and SPREAD down by w, toward
/// the plate's dense, bright, immediate corner. The stored knobs never change;
/// above the zone, and on every other TYPE, `p` itself.
pub fn plate_pull(p: &ReverbParams) -> ReverbParams {
    if !in_plate_zone(p) {
        return *p;
    }
    let w = 1.0 - unit(p.size) / PLATE_ZONE;
    let d = unit(p.diffuse);
    ReverbParams {
        diffuse: d + w * (1.0 - d),
        tone: unit(p.tone) * (1.0 - w),
        predelay: unit(p.predelay) * (1.0 - w),
        shape: unit(p.shape) * (1.0 - w),
        ..*p
    }
}

/// `t`'s row; `None` plays QUAD's laws.
pub fn ranges(t: ReverbType) -> Option<&'static Ranges> {
    match t {
        ReverbType::Room => Some(&ROOM),
        ReverbType::Hall => Some(&HALL),
        ReverbType::Gate => Some(&GATE),
        ReverbType::Reverse => Some(&REVERSE),
        ReverbType::Bloom => Some(&BLOOM),
        ReverbType::Quad => None,
    }
}

/// `lo·(hi/lo)^p`, `p` in 0..=1 (NaN reads 0).
#[inline(never)]
pub fn exp_law(e: Exp, p: f32) -> f32 {
    e.lo * pow2(unit(p) * e.log2_ratio)
}

/// `lo + (hi − lo)·p`, `p` in 0..=1 (NaN reads 0).
pub fn lin((lo, hi): (f32, f32), p: f32) -> f32 {
    lo + (hi - lo) * unit(p)
}

/// QUAD's DAMP: `ring::damp_coef`'s cutoff.
pub fn damp_hz(p: f32) -> f32 {
    11_000.0 * libm::powf(1.5 / 11.0, unit(p))
}
