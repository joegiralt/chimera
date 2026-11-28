// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! 2040: the SSM2040's four OTA stages (spec § 3, ADR 0096). Each stage is
//! a TPT one-pole whose OTA bends the slew on the stage's true error, its
//! output clamped to the chip's ±1 V swing. The global loop is solved
//! linearly in one step, then fed back through the voice's own resonance
//! element: REV2 (the Prophet-5 Rev 1/2) a linear SSM 2020, EXP (the RSF
//! Kobol Expander) a 3080 limiter. VOICE also picks the drive into the chip
//! and, on EXP, a 3080 output stage and the Kobol's make-up gain, which
//! keeps its bass at high RES (ADR 0191). Same parameters. REV2's bass
//! loss is the circuit's, uncompensated.

use super::coef::g_of;
use super::level::{FilterMods, LevelRamp, clip_amount, level_gain};
use super::{Fed, SUB, TapShape, ramps, step_to, tap_g_range};
use crate::block::DiskCode;
use crate::dsp::clampf;
use crate::hw::{BLOCK_SIZE, Cost};
use crate::meter::Clip;
use crate::params::FilterParams;

/// REV2's drive into the chip, in model units (1 is the OTA's knee). Tuned
/// with `L_2040` (spec H-new-1): the 1 V/oct test on the limiter, then
/// test 7's full-scale bass loss and test 2's band on α. The Prophet-5's
/// stage-1 gain is 10 K/200 K (R480/R476).
pub const ALPHA_REV2: f32 = 0.1;
/// EXP's drive: 2 × REV2's, +6.0 dB. The Kobol's stage-1 gain is 10 K/100 K
/// (R25/R24) against the Prophet's 10 K/200 K. Never tuned on its own.
pub const ALPHA_EXP: f32 = 2.0 * ALPHA_REV2;
/// Every stage's output swing, both voices: "the output pins are only
/// capable of swinging ±1 V" (SSM 2040 data sheet, design hint 1). The
/// Prophet-5 shows "a 500-mV level" at each pole for a maximum saw
/// (tech manual § 5-13), read as peak, the grittier reading (peak to peak
/// would make it 4·α): 0.5 V is `ALPHA_REV2`, so 1 V is twice it.
pub const R_2040: f32 = 2.0 * ALPHA_REV2;
/// EXP's 3080 output VCA (the Kobol's CI3): R31 10 K into R40 220 Ω turns
/// ±1 V into ±21.5 mV, 0.416 × 2V_T, and the cubic matches `tanh` at 1.5 ×
/// that: `sat_2040(BETA_EXP·y₄)` reads 0.62 at the swing.
pub const BETA_EXP: f32 = 0.62 / R_2040;
pub const INV_BETA_EXP: f32 = R_2040 / 0.62;
/// EXP's stage bend, as a multiple of REV2's (which keeps 1). Each stage's
/// OTA input is a node of R_i 10 K (from the last output), R_f 10 K (its own
/// feedback) and R_a to ground, Kobol 220 Ω (kobol-research.md [SCHEM]; the
/// SSM 2040 data sheet figs. 4/5/9 draw 200 Ω, which would give 2.79). 1 V
/// of stage error lands as `(1/R_f)/(1/R_i + 1/R_f + 1/R_a)` = 21.07 mV =
/// 0.405 × 2V_T (the OTA's knee, data sheet p. 2). In `sat_2040` units
/// (1.5 × that, and 1 V = `R_2040` = 0.2) the argument is 0.608 per volt
/// against REV2's 0.2: 3.04×. The stage is `g·sat(S·v)/S`. The Prophet's
/// stage node is not in the probe notes, so REV2 stays at 1.
pub const STAGE_SCALE_EXP: f32 = {
    let (ri, rf, ra) = (10_000.0f32, 10_000.0f32, 220.0f32);
    let node = 1.0 / (1.0 / ri + 1.0 / rf + 1.0 / ra);
    1.5 * (node / rf) / 0.052 / R_2040
};
/// EXP's feedback limit, its 3080 (the Kobol's CI5, spec B3). It sets
/// EXP's squelch, its self-oscillation level and pitch and its full-scale
/// bass loss. ½ (ADR 0191; ¼ in ADR 0096): at ¼ a full-scale input
/// squelched the ring, which the Kobol keeps over its VCO (+11 dB re the
/// fundamental at RES max, 2026-10-20); at ½ it rings over a full-scale
/// saw, +5.5 dB, and the ±1 V clip, not the limit, sets its level. REV2 has
/// none: its SSM 2020 is linear, and the clip alone bounds its loop.
pub const L_2040: f32 = 0.5;
/// EXP's make-up gain `1 + m(k)`, `m = k·(MAKE_UP_C1 − MAKE_UP_C2·k)`
/// (ADR 0191), on the output, after the 3080 stage, outside the loop. The
/// RSF Kobol Expander loses about half the 4-pole's `1/(1 + k)` bass, flat
/// from 56 Hz to 1.7 kHz, with the same bump over its bass: a RES-made
/// make-up gain, not a shelf. Fitted to its held A1 (56.4 Hz, 2026-10-20,
/// kobol-session): the fundamental against RES 0 at RES knob 5 −3.3 dB and
/// max −7.0, at EXP RES 0.4 and 1 (the comparison's match by bump), where
/// EXP lost −8.3 and −13.9 dB. +5.0 dB at RES 0.4, +6.9 at 1; 0 at RES 0.
pub const MAKE_UP_C1: f32 = 0.6;
pub const MAKE_UP_C2: f32 = 0.0752;
/// REV2's cutoff trim, −13.3 cents, as the Prophet's is trimmed at full
/// resonance (R407/R406): with a linear loop the ±1 V clip rings it +13.6
/// sharp. A ratio on FREQ, once a block.
pub const TRIM_REV2: f32 = 0.992348;
/// EXP's cutoff trim, +36 cents: the circuit-scale stage bend (ADR 0105)
/// rang the self-oscillating loop 11 cents flat, and at `L_2040` ½ the ring
/// reaches the ±1 V clip, which rings it 21–29 cents flatter (ADR 0191),
/// measured. A ratio on FREQ.
pub const TRIM_EXP: f32 = 1.021_012_1;
/// The output level: LEVEL ½ at RES 0 is 0 dB ± 0.5 on both voices.
pub const OUT_2040: f32 = 1.0;
/// The LED's knee, a fraction of the swing: stage 1 asked for more than
/// this lights it, `clip_amount` of the ratio (full at 3 × the knee). REV2
/// reaches it at LEVEL ≈ 0.75 on a full-scale input, EXP at ½.
pub const LED_KNEE: f32 = 0.9;

// The voices differ by the drive ratio alone, and the clip sits at REV2's
// 1 V; a model unit is the OTA's knee, so α stays well inside it.
const _: () = {
    assert!(ALPHA_REV2 > 0.0 && ALPHA_REV2 < 0.5);
    assert!(ALPHA_EXP == 2.0 * ALPHA_REV2 && R_2040 == ALPHA_EXP);
    assert!(BETA_EXP * R_2040 > 0.6199 && BETA_EXP * R_2040 < 0.6201);
    assert!(BETA_EXP * INV_BETA_EXP > 0.9999 && BETA_EXP * INV_BETA_EXP < 1.0001);
    assert!(STAGE_SCALE_EXP > 3.03 && STAGE_SCALE_EXP < 3.05);
    assert!(L_2040 > 0.0 && OUT_2040 > 0.0);
    // `m` is positive over RES (k ≤ 4.21 at RES 1), and flat at the top
    // (its vertex at RES 0.95, within 0.4 % of RES 1's).
    assert!(MAKE_UP_C1 > 0.0 && MAKE_UP_C1 > 4.21 * MAKE_UP_C2);
    assert!(LED_KNEE > 0.0 && LED_KNEE <= 1.0);
};

/// Steady per-sample bills over `OLD_LP24`, as the unit reads them
/// (2026-10-19, rev V, ROUTING bench, run 2, `/VOICE` slope): REV2 78, EXP
/// 136. The host count was 15 and 40 (private #642).
const COST_REV2: u32 = 78;
const COST_EXP: u32 = 136;

/// What feeds the loop back: each voice's own circuit (spec § 3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ResElement {
    /// The Prophet's half SSM 2020, run as a linear VCA: no limiter.
    Ssm2020Linear,
    /// The Kobol's CA3080: `u = x − L·sat((x − u_l)/L)`.
    Ca3080 { limit: f32 },
}

/// A voice as a type: the loop is compiled once per voice, its elements
/// constants. Sealed: `Rev2` and `Exp` are the only ones, so no invalid
/// voice can be named (each const reads `K2040Voice`'s own, one source).
pub trait VoiceSpec: voice::Sealed {
    const VOICE: K2040Voice;
    /// What feeds the loop back.
    const RES: ResElement = Self::VOICE.res();
    /// The 3080 output stage.
    const POST: bool = Self::VOICE.post();
    /// The cutoff trim, a ratio on FREQ.
    const TRIM: f32 = Self::VOICE.trim();
    /// The stages' bend, a multiple of REV2's.
    const STAGE_SCALE: f32 = Self::VOICE.stage_scale();
    /// The make-up gain.
    const MAKE_UP: bool = Self::VOICE.make_up();
}

/// The voices' zero-sized types (`VoiceSpec`).
pub mod voice {
    use super::{K2040Voice, VoiceSpec};

    pub trait Sealed {}

    /// REV2, the Prophet-5 Rev 1/2.
    pub struct Rev2;
    /// EXP, the Kobol Expander.
    pub struct Exp;

    impl Sealed for Rev2 {}
    impl Sealed for Exp {}
    impl VoiceSpec for Rev2 {
        const VOICE: K2040Voice = K2040Voice::Rev2;
    }
    impl VoiceSpec for Exp {
        const VOICE: K2040Voice = K2040Voice::Exp;
    }
}

/// The 2040's VOICE (Filter 13): which circuit's constants it runs. The
/// panel never names either instrument.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum K2040Voice {
    /// The Prophet-5 Rev 1/2: the chip run 6 dB under its swing, a linear
    /// SSM 2020 in the resonance.
    #[default]
    Rev2 = 0,
    /// The RSF Kobol Expander: 6 dB more drive, a 3080 in the resonance,
    /// another after the filter.
    Exp = 1,
}

/// VOICE's screen names, in `K2040Voice::ALL`'s order.
pub static VOICE_LABELS: [&str; 2] = ["REV2", "EXPNDR"];

const _: () = {
    assert!(K2040Voice::ALL.len() == VOICE_LABELS.len());
    let mut i = 0;
    while i < K2040Voice::ALL.len() {
        assert!(K2040Voice::ALL[i] as usize == i);
        i += 1;
    }
};

impl K2040Voice {
    /// In discriminant order, as VOICE steps them.
    pub const ALL: [K2040Voice; 2] = [K2040Voice::Rev2, K2040Voice::Exp];

    pub const fn labels() -> &'static [&'static str; 2] {
        &VOICE_LABELS
    }

    /// The drive into the chip.
    pub const fn alpha(self) -> f32 {
        match self {
            K2040Voice::Rev2 => ALPHA_REV2,
            K2040Voice::Exp => ALPHA_EXP,
        }
    }

    /// `OUT_2040/α`, the output's scale, constant per voice: no divide in
    /// audio. EXP's also undoes POST's `β`.
    const fn out_scale(self) -> f32 {
        match self {
            K2040Voice::Rev2 => OUT_2040 / ALPHA_REV2,
            K2040Voice::Exp => OUT_2040 / ALPHA_EXP * INV_BETA_EXP,
        }
    }

    /// The resonance element.
    pub const fn res(self) -> ResElement {
        match self {
            K2040Voice::Rev2 => ResElement::Ssm2020Linear,
            K2040Voice::Exp => ResElement::Ca3080 { limit: L_2040 },
        }
    }

    /// The cutoff trim, a ratio on FREQ.
    pub const fn trim(self) -> f32 {
        match self {
            K2040Voice::Rev2 => TRIM_REV2,
            K2040Voice::Exp => TRIM_EXP,
        }
    }

    /// The stages' OTA bend, a multiple of REV2's.
    pub const fn stage_scale(self) -> f32 {
        match self {
            K2040Voice::Rev2 => 1.0,
            K2040Voice::Exp => STAGE_SCALE_EXP,
        }
    }

    /// The 3080 output stage: EXP only.
    pub const fn post(self) -> bool {
        matches!(self, K2040Voice::Exp)
    }

    /// The make-up gain: EXP only (ADR 0191).
    pub const fn make_up(self) -> bool {
        matches!(self, K2040Voice::Exp)
    }

    /// The steady bill over LP24, cycles a sample.
    pub const fn cost(self) -> Cost {
        Cost(match self {
            K2040Voice::Rev2 => COST_REV2,
            K2040Voice::Exp => COST_EXP,
        })
    }

    /// `v` as an index into `ALL`, held in range.
    pub fn from_index(v: f32) -> Self {
        Self::ALL[(v.max(0.0) as usize).min(Self::ALL.len() - 1)]
    }
}

impl DiskCode for K2040Voice {
    fn disk_code(self) -> u8 {
        match self {
            K2040Voice::Rev2 => 0,
            K2040Voice::Exp => 1,
        }
    }

    fn disk_ident(self) -> &'static str {
        match self {
            K2040Voice::Rev2 => "REV2",
            K2040Voice::Exp => "EXP",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        match c {
            0 => Some(K2040Voice::Rev2),
            1 => Some(K2040Voice::Exp),
            _ => None,
        }
    }
}

/// RES's feedback `k`: 4 at RES 0.95, the onset every resonant type shares,
/// and 4.21 at RES 1.
#[inline(always)]
pub fn k2040_k(res: f32) -> f32 {
    res * (4.0 / 0.95)
}

/// FB's headroom guard on the 2040 (private #393): its loop can top full scale
/// pre-VCA under full FB at high RES (+5 dB over FB 0 in the demo), so the
/// output leans into `sat_2040`'s knee by FB's depth `d`, 0 none: the
/// output's at most ±1 at full FB, and the curve is continuous in `d`.
#[inline(always)]
fn guard(o: f32, d: f32) -> f32 {
    o + d * (sat_2040(o) - o)
}

/// The C1 cubic, `c − (4/27)·c³` for `c = clamp(v, ±1.5)`: slope 1 at 0,
/// flat at ±1 from ±1.5, no divide.
#[inline(always)]
pub fn sat_2040(v: f32) -> f32 {
    let c = clampf(v, -1.5, 1.5);
    c - (4.0 / 27.0) * c * c * c
}

/// EXP's make-up gain at feedback `k`, `1 + k·(C1 − C2·k)`: 1 at RES 0.
#[inline(always)]
pub fn make_up(k: f32) -> f32 {
    1.0 + k * (MAKE_UP_C1 - MAKE_UP_C2 * k)
}

/// The model's state: four stage integrators and the last block's ramp
/// ends (`None` on a fresh filter, which starts unramped). VOICE is the
/// params', read each block: `Filter` rescales the states when it flips
/// (`rescale`).
#[derive(Clone, Debug, Default)]
pub struct K2040 {
    s: [f32; 4],
    /// One `Option` for the three, as DIRTY's: 8 B under three (ADR 0101's
    /// 2,112 B voice chain).
    last: Option<Ends>,
    /// FB's signal (private #393).
    fbp: f32,
}

/// A block's end values of `g`, `k` and LEVEL's gain; LADDER's too, so a
/// fade between the two hands them across.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ends {
    pub(super) g: f32,
    pub(super) k: f32,
    pub(super) pre: f32,
}

/// The 2040's and LADDER's block ends, `g` at FREQ × `trim`, `k` and
/// LEVEL's gain, stored as the next block's start; and LEVEL's ramp. Out of
/// line: one copy for both types.
#[inline(never)]
pub(super) fn four_pole_ends(
    last: &mut Option<Ends>,
    p: &FilterParams,
    trim: f32,
    fs: u32,
    mods: &FilterMods,
) -> (Ends, Ends, (f32, f32)) {
    let to = Ends {
        g: g_of(p.cutoff * trim, fs as f32),
        k: k2040_k(p.resonance),
        pre: level_gain(p.level),
    };
    let from = last.replace(to).unwrap_or(to);
    let gain = LevelRamp::new((from.pre, to.pre), mods).gain();
    (from, to, gain)
}

/// One sample's coefficients at `g` and `k`: `G = g/(1 + g)`, `D = 1/(1 +
/// k·G⁴)` and the products the loop reads.
#[derive(Clone, Copy)]
struct Coef {
    g: f32,
    /// `g·4/27`: the stage's `g·sat(v) = v·(g − ga·v²)`.
    ga: f32,
    big_g: f32,
    one_g: f32,
    d: f32,
    kd: f32,
    /// EXP's make-up gain.
    make_up: f32,
}

#[inline(always)]
fn coef(g: f32, k: f32) -> Coef {
    let big_g = g / (1.0 + g);
    let g2 = big_g * big_g;
    let d = 1.0 / (1.0 + k * g2 * g2);
    Coef {
        g,
        ga: g * (4.0 / 27.0),
        big_g,
        one_g: 1.0 - big_g,
        d,
        kd: k * d,
        make_up: make_up(k),
    }
}

/// One block's `(from, to)` for `g`, `k` and the input scale `α·gain`.
#[derive(Clone, Copy)]
pub(super) struct Ramps {
    g: (f32, f32),
    k: (f32, f32),
    a: (f32, f32),
    voice: K2040Voice,
}

impl K2040 {
    pub fn new() -> Self {
        Self::default()
    }

    /// One block: the LED's clip, how far stage 1 asked past `LED_KNEE` of
    /// the swing.
    pub fn process(
        &mut self,
        buf: &mut [f32; BLOCK_SIZE],
        p: &FilterParams,
        fs: u32,
        mods: &FilterMods,
    ) -> Clip {
        let r = self.ramps(p, fs, mods);
        let t = TapShape::new(mods, tap_g_range(fs), k2040_k);
        let fb = (mods.fb, tap_g_range(fs));
        let (peak, sum) = self.run(buf, r, t.as_ref(), mods.glide, fb, |_, _| {});
        if !mods.fb.on() {
            self.fbp = 0.0;
        }
        self.settle(sum);
        clip_amount(peak * (1.0 / (LED_KNEE * R_2040)))
    }

    /// `process`, with every sample's stage outputs `y₁..y₄` handed to
    /// `trace` (the stage-swing test).
    #[cfg(feature = "test-support")]
    pub fn process_traced(
        &mut self,
        buf: &mut [f32; BLOCK_SIZE],
        p: &FilterParams,
        fs: u32,
        trace: impl FnMut(usize, &[f32; 4]),
    ) {
        let r = self.ramps(p, fs, &FilterMods::NONE);
        let (_, sum) = self.run(buf, r, None, false, (Fed::OFF, (0.0, 1.0)), trace);
        self.settle(sum);
    }

    /// The block on its voice's loop (`V`'s elements are compile-time in
    /// each), steady or moving; a FREQ or Q tap moves it.
    #[inline(always)]
    fn run(
        &mut self,
        buf: &mut [f32; BLOCK_SIZE],
        r: Ramps,
        tap: Option<&TapShape>,
        glide: bool,
        fb: (Fed, (f32, f32)),
        trace: impl FnMut(usize, &[f32; 4]),
    ) -> (f32, f32) {
        use voice::{Exp, Rev2};
        let still = tap.is_none() && !fb.0.on();
        let steady = still && r.g.0 == r.g.1 && r.k.0 == r.k.1;
        let stepped = still && glide;
        match (r.voice, steady, stepped) {
            (K2040Voice::Rev2, true, _) => self.steady::<Rev2>(buf, r, trace),
            (K2040Voice::Rev2, _, true) => self.stepped::<Rev2>(buf, r, trace),
            (K2040Voice::Rev2, ..) => self.moving::<Rev2>(buf, r, tap, fb, trace),
            (K2040Voice::Exp, true, _) => self.steady::<Exp>(buf, r, trace),
            (K2040Voice::Exp, _, true) => self.stepped::<Exp>(buf, r, trace),
            (K2040Voice::Exp, ..) => self.moving::<Exp>(buf, r, tap, fb, trace),
        }
    }

    /// A NaN or infinite input: the clamps hold every state finite, but at
    /// a rail, so start the next block from rest. `sum` is the block's
    /// inputs summed: not finite exactly when one was not (or the sum of
    /// finite ones overflowed, past any real signal).
    pub(super) fn settle(&mut self, sum: f32) {
        if !sum.is_finite() {
            self.s = [0.0; 4];
        }
    }

    /// A VOICE flip: the states rescaled by `α_new/α_old`, exact for linear
    /// content since the output is `y/α` (spec § 3); `Filter` crossfades
    /// the rest.
    pub fn rescale(&mut self, from: K2040Voice, to: K2040Voice) {
        let ratio = to.alpha() / from.alpha();
        for s in &mut self.s {
            *s *= ratio;
        }
    }

    /// A warm start from another type's `lp` (spec § 1): every stage at
    /// its DC steady state for that input, `lp/(1 + k)` (the loop's bass
    /// loss), in voice `v`'s model units, within the chip's swing.
    pub fn seed(&mut self, lp: f32, v: K2040Voice, res: f32) {
        let s = lp * (v.alpha() / OUT_2040) / (1.0 + k2040_k(res));
        self.s = [clampf(s, -R_2040, R_2040); 4];
    }

    /// `y₄` as another type's `lp` (spec § 1): at the output's scale on
    /// voice `v` and the bass loss undone, `(1 + k)·y₄/α`, the input it is
    /// the DC steady state of. Linear, POST's 3080 aside.
    pub fn y4(&self, v: K2040Voice, res: f32) -> f32 {
        self.s[3] * (OUT_2040 / v.alpha()) * (1.0 + k2040_k(res))
    }

    /// The stages and the ramp ends, which a fade to or from LADDER hands
    /// across (`Filter`'s one four-pole slot, ADR 0101).
    pub(super) fn parts(&self) -> ([f32; 4], Option<Ends>) {
        (self.s, self.last)
    }

    pub(super) fn from_parts(s: [f32; 4], last: Option<Ends>) -> Self {
        Self { s, last, fbp: 0.0 }
    }

    /// This block's ramps, stored as the next block's start.
    #[inline(always)]
    pub(super) fn ramps(&mut self, p: &FilterParams, fs: u32, mods: &FilterMods) -> Ramps {
        let v = p.voice;
        let (from, to, gain) = four_pole_ends(&mut self.last, p, v.trim(), fs, mods);
        Ramps {
            g: mods.spread.g((from.g, to.g)),
            k: mods.spread.k((from.k, to.k)),
            a: (gain.0 * v.alpha(), gain.1 * v.alpha()),
            voice: v,
        }
    }

    /// `g` and `k` held: `G` and `D` once a block. Returns stage 1's peak
    /// demand, `max|s₁ + t₁|`, and the inputs' sum (`settle`).
    #[inline(always)]
    pub(super) fn steady<V: VoiceSpec>(
        &mut self,
        buf: &mut [f32; BLOCK_SIZE],
        r: Ramps,
        mut trace: impl FnMut(usize, &[f32; 4]),
    ) -> (f32, f32) {
        let c = coef(r.g.1, r.k.1);
        let out = Self::out_scale::<V>(r.voice, &c);
        let (mut a, a_step) = (r.a.0, (r.a.1 - r.a.0) / BLOCK_SIZE as f32);
        let (mut peak, mut sum) = (0.0f32, 0.0f32);
        for (i, s) in buf.iter_mut().enumerate() {
            a += a_step;
            sum += *s;
            let (y, d1) = self.tick::<V>(*s * a, &c);
            trace(i, &y);
            peak = crate::dsp::maxnm(peak, d1.abs());
            *s = Self::output::<V>(y[3], out);
        }
        (peak, sum)
    }

    /// A knob glide: `g` and `k` step `STEPS` times to this block's
    /// values, each sub-block the steady loop (ADR 0117).
    #[inline(never)]
    pub(super) fn stepped<V: VoiceSpec>(
        &mut self,
        buf: &mut [f32; BLOCK_SIZE],
        r: Ramps,
        mut trace: impl FnMut(usize, &[f32; 4]),
    ) -> (f32, f32) {
        let (mut a, a_step) = (r.a.0, (r.a.1 - r.a.0) / BLOCK_SIZE as f32);
        let (mut peak, mut sum) = (0.0f32, 0.0f32);
        for (j, sub) in buf.as_chunks_mut::<SUB>().0.iter_mut().enumerate() {
            let c = coef(step_to(r.g, j), step_to(r.k, j));
            let out = Self::out_scale::<V>(r.voice, &c);
            for (i, s) in sub.iter_mut().enumerate() {
                a += a_step;
                sum += *s;
                let (y, d1) = self.tick::<V>(*s * a, &c);
                trace(j * SUB + i, &y);
                peak = crate::dsp::maxnm(peak, d1.abs());
                *s = Self::output::<V>(y[3], out);
            }
        }
        (peak, sum)
    }

    /// `g` and `k` ramp to this block's values, reached on the last sample
    /// (private #53) within an ulp or so, by adding as LEVEL's ramp does, each
    /// sample's through the taps if any (`TapShape`); `G` and `D` divide
    /// exactly every sample (B1).
    #[inline(always)]
    pub(super) fn moving<V: VoiceSpec>(
        &mut self,
        buf: &mut [f32; BLOCK_SIZE],
        r: Ramps,
        tap: Option<&TapShape>,
        (fb, gr): (Fed, (f32, f32)),
        mut trace: impl FnMut(usize, &[f32; 4]),
    ) -> (f32, f32) {
        let n = BLOCK_SIZE as f32;
        let (g_step, k_step) = ((r.g.1 - r.g.0) / n, (r.k.1 - r.k.0) / n);
        let (mut gs, mut ks) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
        ramps(&mut gs, &mut ks, (r.g.0, g_step), (r.k.0, k_step), true);
        if let Some(t) = tap {
            t.apply(&mut gs, &mut ks);
        }
        let (mut a, a_step) = (r.a.0, (r.a.1 - r.a.0) / n);
        let (mut peak, mut sum) = (0.0f32, 0.0f32);
        // FB's loop is bank 2's (ADR 0190); this one runs as it was.
        if fb.on() {
            let a = (r.a.0, (r.a.1 - r.a.0) / n);
            let ran = super::fed::through(|d| {
                let f = if V::VOICE == K2040Voice::Exp {
                    d.exp
                } else {
                    d.rev2
                };
                f(self, buf, &gs, &ks, a, fb, gr)
            });
            if let Some(r) = ran {
                return r;
            }
        }
        for (i, s) in buf.iter_mut().enumerate() {
            a += a_step;
            sum += *s;
            let c = coef(gs[i], ks[i]);
            let (y, d1) = self.tick::<V>(*s * a, &c);
            trace(i, &y);
            peak = crate::dsp::maxnm(peak, d1.abs());
            *s = Self::output::<V>(y[3], Self::out_scale::<V>(r.voice, &c));
        }
        (peak, sum)
    }

    /// The output's scale at `c`: `out_scale`, times EXP's make-up gain.
    #[inline(always)]
    fn out_scale<V: VoiceSpec>(v: K2040Voice, c: &Coef) -> f32 {
        if V::MAKE_UP {
            v.out_scale() * c.make_up
        } else {
            v.out_scale()
        }
    }

    /// `y₄` to the output: `y₄·OUT/α` on REV2; on EXP through the 3080,
    /// `sat(β·y₄)/β·OUT/α`, with `1/β` folded into `out`.
    #[inline(always)]
    fn output<V: VoiceSpec>(y4: f32, out: f32) -> f32 {
        if V::POST {
            sat_2040(BETA_EXP * y4) * out
        } else {
            y4 * out
        }
    }

    /// One sample of the drive-scaled input `x_c`: the four stage outputs
    /// and stage 1's demand before its clamp.
    #[inline(always)]
    fn tick<V: VoiceSpec>(&mut self, x_c: f32, c: &Coef) -> ([f32; 4], f32) {
        let [s1, s2, s3, s4] = self.s;
        // The stages' states through the linear cascade, then the global
        // loop solved linearly, then the voice's resonance element.
        let big_s = c.one_g * (s4 + c.big_g * (s3 + c.big_g * (s2 + c.big_g * s1)));
        let u_l = x_c * c.d - c.kd * big_s;
        let u = match V::RES {
            ResElement::Ssm2020Linear => u_l,
            ResElement::Ca3080 { limit } => x_c - limit * sat_2040((x_c - u_l) * (1.0 / limit)),
        };
        let mut y = [0.0f32; 4];
        let mut x = u;
        let mut d1 = 0.0;
        // `g·sat(S·v)/S = v·(g − ga·S²·v²)`, `v` clamped at ±1.5/S.
        let (vm, ga) = (
            1.5 / V::STAGE_SCALE,
            c.ga * (V::STAGE_SCALE * V::STAGE_SCALE),
        );
        for (i, s) in self.s.iter_mut().enumerate() {
            // The OTA on the true error, scaled by the stage's node.
            let v = clampf(c.one_g * (x - *s), -vm, vm);
            let t = v * (c.g - ga * v * v);
            let d = *s + t;
            if i == 0 {
                d1 = d;
            }
            // The chip's ±1 V swing.
            let yi = clampf(d, -R_2040, R_2040);
            *s = yi + t;
            y[i] = yi;
            x = yi;
        }
        (y, d1)
    }

    /// Forget the last `g`, `k` and LEVEL: the next block starts unramped.
    pub fn hold(&mut self) {
        self.last = None;
    }

    /// A fresh voice's filter: at rest and unramped.
    pub fn reset(&mut self) {
        (self.s, self.fbp) = ([0.0; 4], 0.0);
        self.hold();
    }

    /// Still ringing on voice `v`: a state above −80 dB at the output.
    pub fn rings(&self, v: K2040Voice) -> bool {
        let m = self.s.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        m * (OUT_2040 / v.alpha()) > 1e-4
    }

    /// The raw states, for the bound tests.
    #[cfg(feature = "test-support")]
    pub fn states(&self) -> [f32; 4] {
        self.s
    }
}

/// FB's loop (ADR 0190), linked into bank 2 with `bank2` (`filter::fed`).
pub(super) mod fed {
    use super::super::Fed;
    use super::{K2040, VoiceSpec, coef, guard};
    use crate::hw::BLOCK_SIZE;

    impl K2040 {
        /// `moving`'s loop on voice `V`, each sample's `g` through the FB
        /// signal, the output through FB's headroom guard. Returns stage
        /// 1's peak demand and the inputs' sum.
        #[inline(never)]
        pub(in crate::dsp::filter) fn fed<V: VoiceSpec>(
            &mut self,
            buf: &mut [f32; BLOCK_SIZE],
            gs: &[f32; BLOCK_SIZE],
            ks: &[f32; BLOCK_SIZE],
            (mut a, a_step): (f32, f32),
            fb: Fed,
            gr: (f32, f32),
        ) -> (f32, f32) {
            let (mut peak, mut sum) = (0.0f32, 0.0f32);
            for (i, s) in buf.iter_mut().enumerate() {
                a += a_step;
                sum += *s;
                let c = coef(fb.g(gs[i], i, self.fbp, gr), ks[i]);
                let (y, d1) = self.tick::<V>(*s * a, &c);
                peak = crate::dsp::maxnm(peak, d1.abs());
                // EXP's make-up rides the output into FB and the guard.
                let o = Self::output::<V>(y[3], Self::out_scale::<V>(V::VOICE, &c));
                fb.feed(&mut self.fbp, o);
                *s = guard(o, fb.depth(i));
            }
            (peak, sum)
        }
    }
}
