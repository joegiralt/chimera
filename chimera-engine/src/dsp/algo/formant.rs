// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The formant grain's pure laws (spec § 3): the window `(4x(1 − x))^q`,
//! its SKIRT constants and curves. Those are measured on the host from the
//! window's definition (`formant_laws_test`'s `measure` and `print_curves`).

use super::math::{clampf, sqrt};

/// The carrier's level reference: −12 dB of a full-scale sine's RMS.
pub const R_REF: f32 = 0.251_19;

/// The floor under the exact-energy bracket `1 − ρ`.
pub const BRACKET_FLOOR: f32 = 0.05;

pub const NYQUIST_HZ: f32 = crate::hw::SAMPLE_RATE_HZ / 2.0;

/// FC's floor.
pub(super) const FC_MIN: f32 = 20.0;

/// The width floor `B_min = K_3·f0/2`: SKIRT 3's span in two periods, the
/// same at every SKIRT.
pub fn width_floor(f0: f32) -> f32 {
    Skirt::S3.k() * f0 / 2.0
}

/// One lane's latched law (spec § 3): the band, the window, the gains and
/// the edge fade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FormantLaw {
    /// The carrier, Hz.
    pub fc: f32,
    /// The −3 dB full width, Hz.
    pub bw_eff: f32,
    /// The window's length, periods.
    pub d: f32,
    /// `2 − D`, periods.
    pub slack: f32,
    /// The modulator gain: the raw grain to a peak of 1.
    pub g_m: f32,
    /// The carrier gain: RMS at R, under the peak ceiling.
    pub g_c: f32,
    /// The gain fade where even `B_min` reaches past Nyquist.
    pub edge: f32,
    /// The share of the links' PM the formant takes: what keeps its
    /// spread under Nyquist (`formant_law_pm`); 1 with none.
    pub pm: f32,
    /// The undriven peak, `(p_q·lanes).min(1)`, and the lanes open at once:
    /// what `peak_bound` raises by the drive.
    pub p_hat: f32,
    pub lanes: f32,
}

/// The law at pitch `f0`, carrier `fc` and width `bw` (Hz).
pub fn formant_law(f0: f32, fc: f32, bw: f32, s: Skirt) -> FormantLaw {
    formant_law_pm(f0, fc, bw, s, Drive::NONE)
}

/// How far PM spreads a formant above FC, Hz: `dev`, a plain carrier's
/// peak deviation (Σ 2π·cycles·f_m over the links), levered by the grain
/// delay. The links' PM, scaled by the share `k`, moves the delay at a
/// slope `s` from ½ at rest to 0 at the slack's ends (`delay_shape`, no
/// hard clamp), so the carrier's net PM is `pm·(1 − s·FC/f0)`; for `s` in
/// [0, ½] that is at most `pm·max(1, |FC/f0 − 1|)`, the lever here.
pub fn pm_reach(dev: f32, f0: f32, fc: f32) -> f32 {
    dev * (fc / f0 - 1.0).abs().max(1.0)
}

/// The fastest the grain delay may move, periods per period: the window
/// read `x = (t − o)/D` then runs between 3× backwards and 5× forwards, so
/// its spread stays bounded (Task 11 ruling; measured, every case ≥ 4 dB
/// under −60 dB off the grid, and 1 kHz at LEVEL 99 under −78).
pub const DELAY_SLEW: f32 = 4.0;

/// The delay law's saturation: `v` held to [−1, 1], then `v(3 − v²)/2`.
/// Odd, slope 3/2 at 0 and 0 at ±1, where it lands on ±1 exactly: C¹,
/// and no divide. NaN holds to −1.
#[inline(always)]
pub fn delay_shape(v: f32) -> f32 {
    // Compare and select: `f32::max`'s NaN rule costs the M7 more.
    let v = if v > -1.0 { v } else { -1.0 };
    let v = if v < 1.0 { v } else { 1.0 };
    v * (1.5 - 0.5 * (v * v))
}

/// A grain's PM terms (spec § 3), latched at its start: its delay at
/// rest, half its slack `h`, the scale `1/(3h)` (0 where `h` is) and the
/// bias: 0 for a grain at rest mid-slack (delay `h`), −1 for the reset
/// grain, which opens at once (delay 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrainPm {
    pub rest: f32,
    pub h: f32,
    pub inv_h: f32,
    pub beta: f32,
}

impl GrainPm {
    pub fn new(slack: f32, reset: bool) -> GrainPm {
        let h = slack * 0.5;
        GrainPm {
            rest: if reset { 0.0 } else { h },
            h,
            inv_h: if h > 0.0 { 1.0 / (3.0 * h) } else { 0.0 },
            beta: if reset { -1.0 } else { 0.0 },
        }
    }

    /// How far the links' PM `pm` (cycles) moves the delay from rest, in
    /// `h`: `g = delay_shape(pm/(3h) + β) − β`, so the delay `rest + h·g`
    /// stays on [0, 2h] = [0, slack], C¹ onto both ends, its slope in `pm`
    /// `(1 − v²)/2` ≤ ½. A grain moves both ways from `h`, odd about it,
    /// landing at `|pm| = 3h`; the reset grain only later, from 0 with
    /// slope 0, landing at `pm = 6h`. Slope ½ at rest, not 1: measured,
    /// the modulated alias cases sit 1–11 dB lower (task 11b).
    #[inline(always)]
    pub fn moved(&self, pm: f32) -> f32 {
        delay_shape(pm * self.inv_h + self.beta) - self.beta
    }
}

/// A grain's delay, periods, moved `g` from `rest` (`GrainPm::moved`).
#[inline(always)]
pub fn grain_delay(rest: f32, h: f32, g: f32) -> f32 {
    rest + h * g
}

/// `h·shift·g` cycles as a phase, by `m = delay_scale(h, shift)`: `g`
/// in 2⁻²¹ steps (|g| ≤ 2, in `i32`), times `m`, wrapping. The part of
/// the delay's carrier offset that PM moves; at rest it is 0, and the
/// grain's start holds the rest.
#[inline(always)]
pub fn delay_phase(g: f32, m: u32) -> u32 {
    ((g * 2_097_152.0) as i32 as u32).wrapping_mul(m)
}

/// `h·shift` cycles over 2²¹ as a phase, rounded: `delay_phase`'s
/// scale. Held under 2³² first (an `h·shift` of 2²¹ cycles, far past any
/// FC over f0), so the cast is in range.
pub fn delay_scale(h: f32, shift: f32) -> u32 {
    clampf(h * shift * 2048.0 + 0.5, 0.0, crate::dsp::BELOW_TWO_POW_32) as u32
}

/// What drives a formant's carrier phase this block (spec § 3): the links'
/// PM as a plain carrier's peak deviation `dev` (Hz) and its peak `depth`
/// (cycles), and the feedback's peak (cycles).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drive {
    pub dev: f32,
    pub depth: f32,
    pub feedback: f32,
}

impl Drive {
    pub const NONE: Drive = Drive {
        dev: 0.0,
        depth: 0.0,
        feedback: 0.0,
    };
}

/// The grain signal's peak with its carrier displaced by up to `phi`
/// cycles against the window: each of `lanes` lanes can gain at most
/// `2π·phi` (`|sin(c + δ) − sin c| ≤ |δ|`), so `p̂ + lanes·2π·phi`, at most
/// 1. Continuous in `phi`: no step as feedback or PM rises from 0.
pub fn driven_peak(p_hat: f32, lanes: f32, phi: f32) -> f32 {
    peak_bound(p_hat, lanes, phi).min(1.0)
}

/// `driven_peak` before its ceiling: the bound a block's drive ramps along.
pub fn peak_bound(p_hat: f32, lanes: f32, phi: f32) -> f32 {
    p_hat + lanes * core::f32::consts::TAU * phi
}

/// The modulator gain across a block, tracking `1/min(1, u)` as the peak
/// bound `u` runs linearly from `u` by `du` a sample: `g` at the first
/// sample, then `peak_track` toward each sample's bound, never under
/// `floor`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PeakRamp {
    pub g: f32,
    pub u: f32,
    pub du: f32,
    pub floor: f32,
}

/// The modulator gain's ramp from `g_from` (the last block's) as the peak
/// bound runs linearly from `u0` to `u1` (`peak_bound`) across the block:
/// never over `h = 1/min(1, u)`, so a stepped drive can't pass peak 1
/// (a linear gain ramp lies over `h`, which is convex), and from the old
/// gain to the new with no step. `floor` is the quieter end's gain: `h`
/// is monotone, so never over it.
pub fn peak_ramp(g_from: f32, u0: f32, u1: f32) -> PeakRamp {
    const STEP: f32 = 1.0 / crate::hw::BLOCK_SIZE as f32;
    PeakRamp {
        g: g_from,
        u: u0,
        du: (u1 - u0) * STEP,
        floor: g_from.min(1.0 / u1.min(1.0)),
    }
}

/// One Newton step of `g` toward `1/u`, held at `floor`: `g(2 − u·g)` is
/// never over `1/u` (`1/u − g(2 − ug) = u(g − 1/u)² ≥ 0`), and the error
/// squares each sample, so `g` tracks a moving bound from under it with no
/// divide. Where `u ≥ 1` the floor is 1 and holds it.
#[inline(always)]
pub fn peak_track(g: f32, u: f32, floor: f32) -> f32 {
    // Compare and select: `f32::max`'s NaN rule costs the M7 seven.
    let g = g * (2.0 - u * g);
    if g > floor { g } else { floor }
}

/// `formant_law` under `drive`: the links' PM is scaled by `pm` so `FC +
/// m_q·B_min + pm·pm_reach` stays under Nyquist and the delay moves at
/// most `DELAY_SLEW` periods a period (`pm·dev/f0`); the band narrows
/// toward `B_min` only as far as the room needs. The output never fades
/// for PM, only at the edge, as without it. Feedback and the scaled PM
/// move the carrier against its window (the delay moves both together),
/// so both gains are referenced to `driven_peak`: the signal still peaks
/// at most 1 as a modulator and as a carrier.
pub fn formant_law_pm(f0: f32, fc: f32, bw: f32, s: Skirt, drive: Drive) -> FormantLaw {
    let b_min = width_floor(f0);
    let m = s.m_q();
    let reach = pm_reach(drive.dev, f0, fc);
    let pm = if drive.dev > 0.0 {
        clampf((NYQUIST_HZ - fc - m * b_min) / reach, 0.0, 1.0).min(DELAY_SLEW * f0 / drive.dev)
    } else {
        1.0
    };
    let top = NYQUIST_HZ - pm * reach;
    let room = (top - fc) / m;
    // A scaled depth leaves at least `B_min`: no rounding into the fade.
    let room = if pm > 0.0 && pm < 1.0 {
        room.max(b_min)
    } else {
        room
    };
    let (fc, bw_eff, edge) = if room >= b_min {
        (fc, sqrt(bw * bw + b_min * b_min).min(room), 1.0)
    } else {
        let h = b_min / 2.0;
        let edge = clampf((room - h) / h, 0.0, 1.0);
        (fc.min(top - m * h), b_min, edge)
    };
    let fc = fc.max(FC_MIN);
    let l = s.k() / bw_eff;
    let d = l * f0;
    let lanes = if d > 1.0 { 2.0 } else { 1.0 };
    let p_hat0 = (lane_peak(s, fc * l) * lanes).min(1.0);
    let p_hat = driven_peak(p_hat0, lanes, drive.feedback + pm * drive.depth);
    let bracket = (1.0 - rho(s, 2.0 * fc * l)).max(BRACKET_FLOOR);
    FormantLaw {
        fc,
        bw_eff,
        d,
        slack: 2.0 - d,
        g_m: 1.0 / p_hat,
        g_c: (R_REF / sqrt(d * s.c_q() * bracket)).min(1.0 / p_hat),
        edge,
        pm,
        p_hat: p_hat0,
        lanes,
    }
}

/// The window's exponent, `q = 2^(SKIRT+1)`: how steeply the skirts fall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skirt {
    S0,
    S1,
    S2,
    S3,
}

impl Skirt {
    pub const ALL: [Skirt; 4] = [Skirt::S0, Skirt::S1, Skirt::S2, Skirt::S3];

    /// A stored SKIRT, held to 0–3.
    pub const fn from_code(v: u8) -> Skirt {
        match v {
            0 => Skirt::S0,
            1 => Skirt::S1,
            2 => Skirt::S2,
            _ => Skirt::S3,
        }
    }

    /// Its stored code, 0–3.
    pub const fn code(self) -> u8 {
        match self {
            Skirt::S0 => 0,
            Skirt::S1 => 1,
            Skirt::S2 => 2,
            Skirt::S3 => 3,
        }
    }

    pub const fn q(self) -> u32 {
        2 << self as u32
    }

    /// The span: the formant's −3 dB full width × the window's length.
    pub const fn k(self) -> f32 {
        [1.3748, 1.7341, 2.2910, 3.1208][self as usize]
    }

    /// The window's energy, the mean of `W²`:
    /// `4^(2q)·((2q)!)² / (4q + 1)!`.
    pub const fn c_q(self) -> f32 {
        [0.40635, 0.29954, 0.21653, 0.15486][self as usize]
    }

    /// The −60 dB upper extent from the centre, × BW_eff.
    pub const fn m_q(self) -> f32 {
        [5.528, 2.631, 2.078, 1.985][self as usize]
    }
}

/// `W(x) = (4x(1 − x))^q` on [0, 1], 0 outside (and for NaN).
#[inline]
pub fn window(x: f32, s: Skirt) -> f32 {
    if !(x > 0.0 && x < 1.0) {
        return 0.0;
    }
    let mut u = 4.0 * x * (1.0 - x);
    for _ in 0..=s as u32 {
        u *= u;
    }
    u
}

/// `ρ_q(ν)`, W²'s normalised transform at ν = 2·FC·L: the share of the
/// grain's energy its negative-frequency image cancels. 0 past ν = 12.
pub fn rho(s: Skirt, nu: f32) -> f32 {
    interp(&RHO[s as usize], nu, 0.0)
}

/// `p_q(FC·L)`, the single-lane peak of `W·sin` with the carrier centred;
/// never under the true peak, and 1.0 past FC·L = 16.
pub fn lane_peak(s: Skirt, fcl: f32) -> f32 {
    interp(&PEAK[s as usize], fcl, 1.0)
}

/// The tables' step, in their argument's units.
const NODE: f32 = 0.25;

/// `table` read linearly at `|x| / NODE`; `past` beyond its last node or
/// for NaN.
fn interp<const N: usize>(table: &[f32; N], x: f32, past: f32) -> f32 {
    let t = x.abs() / NODE;
    if t.is_nan() || t > (N - 1) as f32 {
        return past;
    }
    let i = (t as usize).min(N - 2);
    let f = t - i as f32;
    table[i] + (table[i + 1] - table[i]) * f
}

/// `x` cycles as a phase, `(x − ⌊x⌋)·2³²`, wrapping: for any finite `x`.
/// From 2²³ up every `f32` is whole, so it is 0 there (and for ±∞, NaN).
pub fn cycles_to_phase(x: f32) -> u32 {
    if !(x > -8_388_608.0 && x < 8_388_608.0) {
        return 0;
    }
    // |x| < 2²³: the truncation is exact, and so is `x − i`, in (−1, 1).
    let f = x - (x as i32) as f32;
    // |f·2³¹| ≤ 2³¹ − 128 < 2³¹: in i32's range.
    ((f * crate::dsp::TWO_POW_31) as i32 as u32).wrapping_shl(1)
}

static RHO: [[f32; 49]; 4] = [
    [
        1.000000, 0.972292, 0.893024, 0.772997, 0.627836, 0.475025, 0.330814, 0.207662, 0.112737,
        0.047668, 0.009426, -0.008035, -0.011890, -0.008785, -0.003733, 0.000304, 0.002240,
        0.002292, 0.001301, 0.000146, -0.000602, -0.000777, -0.000522, -0.000114, 0.000204,
        0.000316, 0.000238, 0.000069, -0.000082, -0.000146, -0.000120, -0.000041, 0.000037,
        0.000075, 0.000065, 0.000025, -0.000018, -0.000041, -0.000038, -0.000016, 0.000010,
        0.000024, 0.000023, 0.000010, -0.000005, -0.000015, -0.000015, -0.000007, 0.000003,
    ],
    [
        1.000000, 0.983886, 0.936942, 0.863182, 0.768712, 0.660962, 0.547793, 0.436612, 0.333639,
        0.243404, 0.168530, 0.109792, 0.066400, 0.036431, 0.017320, 0.006318, 0.000856, -0.001208,
        -0.001479, -0.001026, -0.000460, -0.000052, 0.000141, 0.000169, 0.000113, 0.000040,
        -0.000013, -0.000033, -0.000030, -0.000015, -0.000000, 0.000008, 0.000009, 0.000005,
        0.000001, -0.000002, -0.000003, -0.000002, -0.000001, 0.000001, 0.000001, 0.000001,
        0.000000, -0.000000, -0.000000, -0.000000, -0.000000, 0.000000, 0.000000,
    ],
    [
        1.000000, 0.991224, 0.965333, 0.923596, 0.868023, 0.801207, 0.726136, 0.645978, 0.563874,
        0.482742, 0.405116, 0.333042, 0.268003, 0.210915, 0.162155, 0.121631, 0.088872, 0.063132,
        0.043496, 0.028975, 0.018588, 0.011420, 0.006668, 0.003657, 0.001847, 0.000828, 0.000301,
        0.000060, -0.000028, -0.000044, -0.000034, -0.000019, -0.000007, -0.000000, 0.000002,
        0.000002, 0.000001, 0.000001, 0.000000, -0.000000, -0.000000, -0.000000, -0.000000,
        0.000000, 0.000000, 0.000000, 0.000000, 0.000000, -0.000000,
    ],
    [
        1.000000, 0.995407, 0.981750, 0.959392, 0.928920, 0.891119, 0.846943, 0.797472, 0.743871,
        0.687347, 0.629102, 0.570296, 0.512007, 0.455205, 0.400726, 0.349258, 0.301334, 0.257329,
        0.217471, 0.181850, 0.150432, 0.123081, 0.099580, 0.079647, 0.062961, 0.049175, 0.037935,
        0.028893, 0.021719, 0.016106, 0.011776, 0.008485, 0.006020, 0.004203, 0.002886, 0.001946,
        0.001288, 0.000835, 0.000529, 0.000328, 0.000198, 0.000116, 0.000066, 0.000036, 0.000019,
        0.000009, 0.000004, 0.000002, 0.000001,
    ],
];
static PEAK: [[f32; 65]; 4] = [
    [
        0.000000, 0.224792, 0.421096, 0.576893, 0.690906, 0.770281, 0.825184, 0.863716, 0.891370,
        0.911695, 0.926977, 0.938706, 0.947879, 0.955173, 0.961060, 0.965874, 0.969858, 0.973190,
        0.976004, 0.978400, 0.980457, 0.982236, 0.983784, 0.985140, 0.986333, 0.987388, 0.988327,
        0.989165, 0.989916, 0.990592, 0.991202, 0.991755, 0.992258, 0.992716, 0.993135, 0.993519,
        0.993871, 0.994196, 0.994495, 0.994772, 0.995029, 0.995267, 0.995489, 0.995695, 0.995888,
        0.996067, 0.996236, 0.996394, 0.996542, 0.996681, 0.996812, 0.996935, 0.997052, 0.997161,
        0.997265, 0.997363, 0.997457, 0.997545, 0.997628, 0.997708, 0.997784, 0.997855, 0.997924,
        0.997989, 0.998051,
    ],
    [
        0.000000, 0.163489, 0.315352, 0.448337, 0.558975, 0.647377, 0.716203, 0.769263, 0.810186,
        0.841960, 0.866877, 0.886640, 0.902500, 0.915374, 0.925938, 0.934696, 0.942025, 0.948214,
        0.953481, 0.957997, 0.961897, 0.965285, 0.968247, 0.970850, 0.973148, 0.975188, 0.977007,
        0.978634, 0.980096, 0.981413, 0.982605, 0.983687, 0.984672, 0.985570, 0.986392, 0.987147,
        0.987840, 0.988479, 0.989069, 0.989616, 0.990122, 0.990593, 0.991030, 0.991438, 0.991819,
        0.992175, 0.992509, 0.992821, 0.993115, 0.993391, 0.993650, 0.993895, 0.994126, 0.994344,
        0.994550, 0.994745, 0.994930, 0.995105, 0.995272, 0.995430, 0.995580, 0.995723, 0.995859,
        0.995989, 0.996113,
    ],
    [
        0.000000, 0.117333, 0.230193, 0.335293, 0.430125, 0.513439, 0.585091, 0.645677, 0.696385,
        0.738603, 0.773702, 0.802927, 0.827342, 0.847833, 0.865122, 0.879795, 0.892319, 0.903071,
        0.912354, 0.920413, 0.927446, 0.933614, 0.939048, 0.943858, 0.948133, 0.951948, 0.955365,
        0.958437, 0.961208, 0.963714, 0.965989, 0.968060, 0.969949, 0.971678, 0.973263, 0.974720,
        0.976063, 0.977302, 0.978449, 0.979511, 0.980497, 0.981415, 0.982270, 0.983067, 0.983812,
        0.984510, 0.985163, 0.985776, 0.986353, 0.986895, 0.987405, 0.987887, 0.988342, 0.988771,
        0.989177, 0.989562, 0.989927, 0.990273, 0.990601, 0.990914, 0.991211, 0.991493, 0.991763,
        0.992019, 0.992264,
    ],
    [
        0.000000, 0.083587, 0.165523, 0.244482, 0.319260, 0.388949, 0.452962, 0.511046, 0.563199,
        0.609627, 0.650702, 0.686888, 0.718683, 0.746587, 0.771077, 0.792587, 0.811512, 0.828194,
        0.842937, 0.855999, 0.867605, 0.877948, 0.887190, 0.895475, 0.902921, 0.909633, 0.915700,
        0.921198, 0.926194, 0.930744, 0.934899, 0.938701, 0.942188, 0.945394, 0.948346, 0.951070,
        0.953589, 0.955922, 0.958086, 0.960098, 0.961971, 0.963717, 0.965347, 0.966872, 0.968299,
        0.969638, 0.970894, 0.972075, 0.973186, 0.974233, 0.975221, 0.976153, 0.977035, 0.977868,
        0.978658, 0.979407, 0.980117, 0.980791, 0.981432, 0.982042, 0.982622, 0.983175, 0.983702,
        0.984204, 0.984684,
    ],
];
