// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Slider laws (spec § 1 "Sliders are positions") and the RC constants.

use crate::dsp::fast_exp2;
use crate::dsp::modulator::EnvSpeed;

/// An exponential slider: `q = min · (max/min)^p = min · 2^(p·oct)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub min: f32,
    /// `log2(max / min)`.
    pub oct: f32,
}

impl Range {
    /// The quantity at position `p` (clamped to 0..1): one `fast_exp2`.
    #[expect(clippy::manual_clamp, reason = "max/min, not clamp: NaN clamps too")]
    pub fn at(self, p: f32) -> f32 {
        self.min * fast_exp2(p.max(0.0).min(1.0) * self.oct)
    }
}

/// Envelope A's ranges at one SPEED, seconds: the manual's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeedRanges {
    pub hold: Range,
    pub attack: Range,
    pub dec_rel: Range,
}

pub const fn speed_ranges(s: EnvSpeed) -> SpeedRanges {
    const fn r(min: f32, oct: f32) -> Range {
        Range { min, oct }
    }
    match s {
        // H 0.001 ms – 2.5 s, A 0.2 ms – 1.5 s, D and R 0.6 ms – 2.5 s.
        EnvSpeed::Fast => SpeedRanges {
            hold: r(1e-6, 21.253_497),
            attack: r(2e-4, 12.872_675),
            dec_rel: r(6e-4, 12.024_678),
        },
        // H 0.001 ms – 10 s, A 2 ms – 10 s, D and R 3.5 ms – 10 s.
        EnvSpeed::Med => SpeedRanges {
            hold: r(1e-6, 23.253_497),
            attack: r(2e-3, 12.287_712),
            dec_rel: r(3.5e-3, 11.480_357),
        },
        // H 0.001 ms – 60 s, A 9.3 ms – 60 s, D and R 30 ms – 60 s.
        EnvSpeed::Slow => SpeedRanges {
            hold: r(1e-6, 25.838_459),
            attack: r(9.3e-3, 12.655_444),
            dec_rel: r(3e-2, 10.965_784),
        },
    }
}

/// `log2` of an RC stage's per-sample retention, `−1 / (τ·fs·ln 2)`.
pub fn rc_k(tau: f32, fs: f32) -> f32 {
    -1.0 / (tau * fs * core::f32::consts::LN_2)
}

/// The per-sample step toward the target, `c = 1 − 2^k` (spec `rc_coeff`).
pub fn rc_coeff(k: f32) -> f32 {
    1.0 - fast_exp2(k)
}

/// Envelope B's ranges (spec § Envelope B): ENV RISE and FALL 2 ms – 5 s.
pub const B_TIME: Range = Range {
    min: 2e-3,
    oct: 11.287_712,
};
/// LFO RATE, 0.05 – 800 Hz.
pub const B_RATE: Range = Range {
    min: 0.05,
    oct: 13.965_784,
};
/// An LFO slot's FUNC RATE, 0.05 – 93.75 Hz: B's LFO range up to the
/// block rate ÷ 8 at 48 kHz (`block_rate_max`), where a per-block slot
/// stops (ADR 0177). The stored RISE is B's position, `B_RATE`, up to
/// `LFO_RISE_MAX`; this is its knob, 0..1 over that.
pub const LFO_RATE: Range = Range {
    min: 0.05,
    oct: 10.872_675,
};
/// The stored RISE at `LFO_RATE`'s top: `B_RATE.at(LFO_RISE_MAX)` is
/// 93.75 Hz. A save above it loads clamped to it.
pub const LFO_RISE_MAX: f32 = LFO_RATE.oct / B_RATE.oct;
/// BURST pulse RATE, 0.05 Hz – 1 kHz.
pub const BURST_RATE: Range = Range {
    min: 0.05,
    oct: 14.287_712,
};
/// BURST LENGTH, 10 ms – 20 s.
pub const BURST_LEN: Range = Range {
    min: 0.01,
    oct: 10.965_784,
};
/// GLIDE TIME (private #254), 1 ms – 2 s: a steal's glide, about there (95 %).
pub const GLIDE_TIME: Range = Range {
    min: 1e-3,
    oct: 10.965_784,
};
/// CUTOFF, 20 Hz – 20 kHz (ADR 0107): its display is linear in octaves.
pub const CUTOFF_HZ: Range = Range {
    min: 20.0,
    oct: 9.965_784,
};
/// TAPE STRETCH's LENGTH (ADR 0204), 0.25 – 8 s.
pub const STRETCH_LENGTH: Range = Range {
    min: 0.25,
    oct: 5.0,
};
/// TAPE STRETCH's GRAIN (ADR 0204), 30 – 250 ms.
pub const GRAIN_SIZE: Range = Range {
    min: 0.03,
    oct: 3.058_894,
};
/// TAPE SCRUB's LENGTH (ADR 0205), 2 ms – 2 s: `scrub::LoopTime`'s law.
pub const SCRUB_LENGTH: Range = Range {
    min: 0.002,
    oct: 9.965_784,
};
/// TAPE's FADE and SCRUB's DRAG (ADR 0203), 10 – 500 ms: `drag_s`.
pub const DRAG_TIME: Range = Range {
    min: 0.01,
    oct: 5.643_856,
};
/// A B slot evaluated per block stops its rates here: the block rate ÷ 8
/// (spec § Rates), 93.75 Hz at 48 kHz and 86.1 Hz at 44.1 kHz.
pub fn block_rate_max(sample_rate: u32) -> f32 {
    sample_rate as f32 / chimera_hal::BLOCK_SIZE as f32 / 8.0
}

/// SHAPE's curve, `f(x) = x / (x + (1 − x)·w)`; linear (and no divide) at `w` = 1.
pub fn curve(x: f32, w: f32) -> f32 {
    if w == 1.0 { x } else { x / (x + (1.0 - x) * w) }
}

/// `f⁻¹(y) = w·y / (1 − y + w·y)`.
pub fn curve_inv(y: f32, w: f32) -> f32 {
    if w == 1.0 {
        y
    } else {
        w * y / (1.0 - y + w * y)
    }
}

/// SHAPE's position to `w = 2^(4·(2·SHAPE − 1))`; exactly 1 at the centre.
#[expect(clippy::manual_clamp, reason = "max/min, not clamp: NaN clamps too")]
pub fn shape_w(shape: f32) -> f32 {
    fast_exp2(4.0 * (2.0 * shape.max(0.0).min(1.0) - 1.0))
}

/// TILT: rise over the fraction `r` of a cycle, fall over the rest.
/// `u = p/r` rising, `(1 − p)/(1 − r)` falling; r = 0 is `1 − p`, r = 1 is `p`.
pub fn tilt(p: f32, r: f32) -> f32 {
    if p < r {
        p / r
    } else if r < 1.0 {
        (1.0 - p) / (1.0 - r)
    } else {
        p
    }
}

/// How a slider cell reads (the approved mockups): a time or rate on its
/// range, or a percentage, phase or bend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Law {
    Hold(EnvSpeed),
    Attack(EnvSpeed),
    DecRel(EnvSpeed),
    BTime,
    BRate,
    /// An LFO slot's FUNC RATE (`LFO_RATE`).
    LfoRate,
    /// CLASSIC RATE: Hz, linear over 0.01–20.
    LfoHz,
    BurstRate,
    BurstLen,
    GlideTime,
    /// CUTOFF's Hz (ADR 0107).
    Cutoff,
    /// STRETCH's LENGTH and GRAIN (ADR 0204); WALK's LENGTH under TRON
    /// once through is the same law (ADR 0203).
    StretchLength,
    GrainSize,
    /// SCRUB's LENGTH, a time (`SCRUB_LENGTH`), its text the UI door's.
    ScrubLength,
    /// FADE and DRAG, a time (`DRAG_TIME`), its text the UI door's.
    DragTime,
    /// WALK's FADE once through: `DragTime`, its top step HOLD; its text
    /// the UI door's.
    FadeHold,
    /// STRETCH's and SCRUB's SPEED on MOTION (−1..1): a factor of the
    /// source's own, its text the UI door's (`stretch::time_speed`, and
    /// SCRUB's `2 · MOTION`). Bipolar: 0 at the middle.
    StretchSpeed,
    ScrubSpeed,
    /// A Part's TILT (ADR 0284), a step of `part_eq::Tilt` on its 128:
    /// its text, in dB, the UI door's. Bipolar: flat at the middle.
    EqTilt,
    /// The delay's TIME under SYNC (ADR 0302): a place in its notes
    /// (`delay::DelayNote`), its text, the note that plays, the UI door's.
    DelayNote,
    Phase,
    Pct,
    Curve,
    Tilt,
}

impl Law {
    pub fn range(self) -> Option<Range> {
        Some(match self {
            Law::Hold(s) => speed_ranges(s).hold,
            Law::Attack(s) => speed_ranges(s).attack,
            Law::DecRel(s) => speed_ranges(s).dec_rel,
            Law::BTime => B_TIME,
            Law::BRate => B_RATE,
            Law::LfoRate => LFO_RATE,
            Law::BurstRate => BURST_RATE,
            Law::BurstLen => BURST_LEN,
            Law::GlideTime => GLIDE_TIME,
            Law::Cutoff => CUTOFF_HZ,
            Law::StretchLength => STRETCH_LENGTH,
            Law::GrainSize => GRAIN_SIZE,
            Law::Phase
            | Law::Pct
            | Law::Curve
            | Law::Tilt
            | Law::LfoHz
            | Law::StretchSpeed
            | Law::ScrubSpeed
            | Law::EqTilt
            | Law::DelayNote
            | Law::ScrubLength
            | Law::DragTime
            | Law::FadeHold => return None,
        })
    }
}
