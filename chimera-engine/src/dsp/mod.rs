// Copyright 2012 Emilie Gillet (stmlib's SoftClip in fast_tanh, MIT; notice: see dsp/modal/mod.rs)
// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later AND MIT

/// Convert MIDI note number to frequency in Hz.
pub fn note_to_freq(note: u8) -> f32 {
    440.0 * libm::powf(2.0, (note as f32 - 69.0) / 12.0)
}

/// 1024-entry sine lookup table for fast DSP sin approximation.
static SINE_LUT: [f32; 1024] = {
    use core::f64::consts::{FRAC_PI_2, PI, TAU};
    let mut table = [0.0f32; 1024];
    let mut i = 0;
    while i < 1024 {
        let t = i as f64 / 1024.0;
        let x = t * TAU;
        // Onto ±π, then folded onto ±π/2 (sin(π − x) = sin x), where the
        // series to x¹¹ is exact to f32: its x¹³ term there is 3.5e-7,
        // where at π it was 4.6e-4 (private #352).
        let x = x - (TAU * ((x / TAU + 0.5) as i64 as f64));
        let x = if x > FRAC_PI_2 {
            PI - x
        } else if x < -FRAC_PI_2 {
            -PI - x
        } else {
            x
        };
        let x2 = x * x;
        let x3 = x2 * x;
        let x5 = x3 * x2;
        let x7 = x5 * x2;
        let x9 = x7 * x2;
        let x11 = x9 * x2;
        let s = x - x3 / 6.0 + x5 / 120.0 - x7 / 5040.0 + x9 / 362880.0 - x11 / 39916800.0;
        table[i] = s as f32;
        i += 1;
    }
    table
};

/// `√x`, correctly rounded: the FPU's VSQRT on the M7 (14 cycles), libm's
/// on the host, so both give the same bits (libm's own `sqrtf` is a
/// software loop on this target).
#[inline(always)]
pub fn sqrt(x: f32) -> f32 {
    #[cfg(all(target_arch = "arm", target_feature = "vfp2"))]
    {
        let r: f32;
        // SAFETY: one register-to-register VFP op; no memory or stack
        // touched. It may set FPSCR's IOC (negative input) or IXC flags;
        // nothing reads them.
        unsafe {
            core::arch::asm!("vsqrt.f32 {r}, {x}", r = lateout(sreg) r, x = in(sreg) x,
                options(pure, nomem, nostack));
        }
        r
    }
    #[cfg(not(all(target_arch = "arm", target_feature = "vfp2")))]
    {
        libm::sqrtf(x)
    }
}

/// `a.max(b)` as VMAXNM on the M7: one instruction, where `f32::max`
/// compiles to two compares, two selects and two FPSCR reads. They agree
/// on every input but a signalling NaN, which no arithmetic makes: a peak
/// meter's `peak.max(x.abs())` (never −0) is the same bits either way.
#[inline(always)]
pub fn maxnm(a: f32, b: f32) -> f32 {
    #[cfg(all(target_arch = "arm", target_feature = "vfp2"))]
    {
        let r: f32;
        // SAFETY: one register-to-register VFP op (FPv5's VMAXNM); no
        // memory or stack touched. It may set FPSCR's IOC on a signalling
        // NaN; nothing reads it.
        unsafe {
            core::arch::asm!("vmaxnm.f32 {r}, {a}, {b}", r = lateout(sreg) r, a = in(sreg) a,
                b = in(sreg) b, options(pure, nomem, nostack));
        }
        r
    }
    #[cfg(not(all(target_arch = "arm", target_feature = "vfp2")))]
    {
        a.max(b)
    }
}

/// Fast sine approximation using 1024-entry LUT with linear interpolation.
/// Input: theta in radians, wrapped; the range is `fast_sin_turns`'s in turns.
/// ~10 cycles on Cortex-M7 vs ~500 for libm::sinf.
#[inline(always)]
pub fn fast_sin(theta: f32) -> f32 {
    const INV_TAU: f32 = 1.0 / core::f32::consts::TAU;
    fast_sin_turns(theta * INV_TAU)
}

/// `fast_sin` of `turn` whole turns, exact to the table for |turn| < 2³¹
/// (past 2²⁴ every f32 is a whole turn, so 0). Outside that, ±inf and NaN
/// never panic but give no meaningful value.
#[inline(always)]
pub fn fast_sin_turns(turn: f32) -> f32 {
    // Into [0, 1]: the i32 cast truncates toward zero, one less for negatives.
    // Wrapping ops compile to the same code and only differ where the cast
    // saturates, outside the range above.
    let mut t = turn;
    t -= if t >= 0.0 {
        t as i32 as f32
    } else {
        (t as i32).wrapping_sub(1) as f32
    };
    let idx_f = t * 1024.0;
    let idx = idx_f as usize;
    let frac = idx_f - idx as f32;
    let a = SINE_LUT[idx & 1023];
    let b = SINE_LUT[idx.wrapping_add(1) & 1023];
    a + (b - a) * frac
}

/// Xorshift32 (13, 17, 5): the next state, kept and returned; a zero
/// state stays zero, so seed it.
#[inline]
pub(crate) fn xorshift32(state: &mut u32) -> u32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    *state
}

/// Xorshift32 white noise in [−1, 1]; a zero state stays zero, so seed it.
#[inline]
pub(crate) fn xorshift_noise(state: &mut u32) -> f32 {
    (xorshift32(state) as i32) as f32 / i32::MAX as f32
}

/// sin(2π·phase) for phase in [0, 1): a parabola with one correction step
/// on the folded phase; absolute error below 0.001. `f32` only.
#[inline(always)]
pub fn sin_turns(phase: f32) -> f32 {
    let x = 2.0 * phase - 1.0;
    let y = 4.0 * x * (1.0 - x.abs());
    -(y + 0.224 * (y * y.abs() - y))
}

/// The bus's idle skips (private #793): each skips a block's work only where the
/// work's result is known bit for bit. Off, every block runs in full: the
/// tests that compare the two paths.
#[cfg(any(test, feature = "test-support"))]
pub static NEVER_SKIP: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Held by a lib test while it flips `NEVER_SKIP`: the flag is one global
/// and the harness runs tests in parallel, so two flippers would see each
/// other's. Released on drop, a panic's unwind too.
#[cfg(test)]
pub(crate) struct SkipLock;

#[cfg(test)]
static SKIP_HELD: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
impl SkipLock {
    pub(crate) fn take() -> Self {
        while SKIP_HELD.swap(true, core::sync::atomic::Ordering::Acquire) {
            core::hint::spin_loop();
        }
        Self
    }
}

#[cfg(test)]
impl Drop for SkipLock {
    fn drop(&mut self) {
        SKIP_HELD.store(false, core::sync::atomic::Ordering::Release);
    }
}

/// Whether an idle skip may run (always, outside the tests).
#[inline(always)]
pub fn may_skip() -> bool {
    #[cfg(any(test, feature = "test-support"))]
    {
        !NEVER_SKIP.load(core::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        true
    }
}

/// The idle skips, for the tests' count of which ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    Delay,
    Chorus,
    Ring,
    Decimator,
    Interpolators,
    Unheard,
    TailGate,
    Pairs,
}

/// How many times each `Skip` ran (tests only).
#[cfg(any(test, feature = "test-support"))]
pub static SKIPS: [core::sync::atomic::AtomicU32; 8] =
    [const { core::sync::atomic::AtomicU32::new(0) }; 8];

/// Counts a skip (tests only; nothing in firmware).
#[inline(always)]
pub fn skipped(k: Skip) {
    #[cfg(any(test, feature = "test-support"))]
    SKIPS[k as usize].fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = k;
}

/// Every sample of `x` is +0.0, bit for bit.
#[inline(always)]
pub fn all_pos_zero(x: &[f32]) -> bool {
    // Early out: a sounding block costs a sample or two, not the block.
    x.iter().all(|v| v.to_bits() == 0)
}

/// One block per side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stereo {
    pub l: [f32; chimera_hal::BLOCK_SIZE],
    pub r: [f32; chimera_hal::BLOCK_SIZE],
}

impl Stereo {
    pub const SILENT: Self = Self {
        l: [0.0; chimera_hal::BLOCK_SIZE],
        r: [0.0; chimera_hal::BLOCK_SIZE],
    };
}

/// Fast tanh: the Padé approximant x(27 + x²) / (27 + 9x²), clamped to ±1
/// beyond |x| = 3, where it meets ±1. One divide, no libm call. Measured
/// against tanh it is off by up to 0.0236 absolute (near |x| = 1.57) and
/// 2.6 % relative (near |x| = 1.45); within 0.004 for |x| ≤ 0.5. It is
/// stmlib's `SoftClip` (`dsp/dsp.h`, Copyright 2012 Emilie Gillet, MIT;
/// ADR 0097).
#[inline(always)]
pub fn fast_tanh(x: f32) -> f32 {
    if x > 3.0 {
        1.0
    } else if x < -3.0 {
        -1.0
    } else {
        let x2 = x * x;
        x * (27.0 + x2) / (27.0 + 9.0 * x2)
    }
}

/// `2^x`, exact at integers, relative error below 1e-6 (spec § Signal flow).
pub use self::algo::math::exp2 as fast_exp2;
/// `log2(x)` for `x > 0`, absolute error below 3e-5.
pub use self::algo::math::log2 as fast_log2;

/// `x` held to `[lo, hi]` without a panic path.
pub use self::algo::math::clampf;
/// 2³¹, 2³² and the largest `f32` below 2³²: the scales between a `u32`
/// phase or word and an `f32`. Each is exact; `lossy_float_literal` reads
/// the decimal digits, which `f32` prints shorter.
#[expect(clippy::lossy_float_literal, reason = "2³¹ is exact in f32")]
pub const TWO_POW_31: f32 = 2_147_483_648.0;
#[expect(clippy::lossy_float_literal, reason = "2³² is exact in f32")]
pub const TWO_POW_32: f32 = 4_294_967_296.0;
#[expect(clippy::lossy_float_literal, reason = "2³² − 256 is exact in f32")]
pub const BELOW_TWO_POW_32: f32 = 4_294_967_040.0;

/// dB a doubling of level: 20·log10(2). The one constant the compressor,
/// the reverb's duck and PRT's meters convert by.
pub const DB_PER_OCTAVE: f32 = 6.020_6;

/// An `f32` in 0..=1; NaN is 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct Unit(f32);

impl Unit {
    pub const ZERO: Self = Self(0.0);
    pub const ONE: Self = Self(1.0);

    pub const fn new(v: f32) -> Self {
        Self(clampf(v, 0.0, 1.0))
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

/// A linear gain, 0 or more and finite (NaN is 0).
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct Gain(f32);

impl Gain {
    pub const ZERO: Self = Self(0.0);
    pub const UNITY: Self = Self(1.0);

    pub const fn new(v: f32) -> Self {
        Self(clampf(v, 0.0, f32::MAX))
    }

    pub const fn get(self) -> f32 {
        self.0
    }

    /// One gain after the other. Two finite gains 0 or more multiply to 0
    /// or more, never NaN; an overflow saturates at `f32::MAX`.
    #[inline(always)]
    pub const fn times(self, g: Gain) -> Self {
        Self((self.0 * g.0).min(f32::MAX))
    }
}

/// A frequency in Hz, 0..=24 000 (the rate's Nyquist); NaN is 0.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Hz(f32);

impl Hz {
    pub const fn new(v: f32) -> Hz {
        Hz(clampf(v, 0.0, crate::hw::SAMPLE_RATE_HZ / 2.0))
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

/// A level in dB, finite; NaN is 0 dB.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct Db(f32);

impl Db {
    pub const ZERO: Db = Db(0.0);

    pub const fn new(v: f32) -> Db {
        Db(if v.is_nan() {
            0.0
        } else {
            clampf(v, -f32::MAX, f32::MAX)
        })
    }

    pub const fn get(self) -> f32 {
        self.0
    }
}

/// A send's stored level: a Part's CHORUS, DELAY and REVERB sends and the
/// delay's REV SEND, 0..=1, shown 0–127 on the 1/128 grid (MIDI, NRPN and
/// the editor write between). It reaches an effect only as `gain`, the
/// squared taper (ADR 0278).
#[derive(Clone, Copy, Default, PartialEq, PartialOrd)]
pub struct SendLevel(Unit);

/// Its value alone, as the plain `f32` it was (the neutral Sound's pinned
/// dump, ADR 0087).
impl core::fmt::Debug for SendLevel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(&self.get(), f)
    }
}

impl SendLevel {
    pub const OFF: Self = Self(Unit::ZERO);
    pub const FULL: Self = Self(Unit::ONE);

    pub const fn new(v: f32) -> Self {
        Self(Unit::new(v))
    }

    /// Step `N` of 128 on the knob's grid; past 128 does not compile.
    pub const fn step<const N: u8>() -> Self {
        const { assert!(N <= 128, "a send step is 0..=128") };
        Self(Unit::new(N as f32 / 128.0))
    }

    pub const fn get(self) -> f32 {
        self.0.get()
    }

    /// The gain it feeds its effect: level², so 0 is off, the top unity,
    /// half −12 dB and the first step −84 dB (ADR 0278).
    #[inline(always)]
    pub const fn gain(self) -> Gain {
        let l = self.0.get();
        Gain(l * l)
    }

    /// The grid level whose `gain` is nearest `g` (at most 1): how a send
    /// voiced on the old linear knob keeps its sound (ADR 0278).
    pub fn from_gain(g: Gain) -> Self {
        Self::new(libm::roundf(libm::sqrtf(g.get()) * 128.0) / 128.0)
    }

    /// Its step on the 1/128 grid, `None` between steps.
    pub fn grid_step(self) -> Option<u8> {
        let n = self.get() * 128.0;
        (n == libm::roundf(n)).then_some(n as u8)
    }
}

pub mod algo;
pub mod chorus;
pub mod comp;
pub mod dc_blocker;
pub mod delay;
pub mod drum;
pub mod ease;
pub mod engines;
pub mod envelope;
pub mod filter;
pub mod fx_bus;
pub mod gate;
pub mod glide;
pub mod grain;
pub mod halfband;
pub mod knobs;
pub mod lfo;
pub mod limiter;
pub mod lpg;
pub mod master_out;
pub mod modal;
pub mod modulator;
pub mod prism;
pub mod rev;
pub mod reverb;
pub mod ring;
pub mod skips;
pub mod tape;
pub mod tape_engine;
pub mod va;
pub mod voice;
pub mod voice_fx;

#[cfg(test)]
mod sine_lut_tests {
    /// private #352: the table folded onto a quarter turn before its series is
    /// exact to f32 (the x¹³ term at ¼ turn is 3.5e-7), so `fast_sin_turns`
    /// errs only by its interpolation, (2π/1024)²/8 = 4.7e-6.
    #[test]
    fn fast_sin_turns_errs_only_by_its_interpolation() {
        let worst = (0..65_536)
            .map(|i| {
                let t = i as f32 / 65_536.0;
                (super::fast_sin_turns(t) - libm::sin(core::f64::consts::TAU * t as f64) as f32)
                    .abs()
            })
            .fold(0.0f32, f32::max);
        assert!(worst < 6e-6, "worst {worst}");
    }

    /// Whole turns and their fractions agree with sin up to |turn| < 2³¹,
    /// either sign; past 2²⁴ every f32 is a whole turn.
    #[test]
    fn fast_sin_turns_holds_its_range() {
        let mut turn = 1.0e-3f32;
        while turn < 2.0e9 {
            for each in [turn, -turn, turn + 0.25, -turn - 0.25] {
                let reference = libm::sin(core::f64::consts::TAU * (each as f64).fract()) as f32;
                let got = super::fast_sin_turns(each);
                assert!(
                    (got - reference).abs() < 6e-6,
                    "{each}: {got} vs {reference}"
                );
            }
            turn *= 1.37;
        }
    }

    /// Outside the range nothing panics, even with overflow checks on.
    #[test]
    fn fast_sin_turns_never_panics() {
        for turn in [
            3.0e9,
            -3.0e9,
            f32::MAX,
            f32::MIN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            let _: f32 = super::fast_sin_turns(turn);
        }
        assert!(super::fast_sin_turns(f32::NAN).is_nan());
    }
}
