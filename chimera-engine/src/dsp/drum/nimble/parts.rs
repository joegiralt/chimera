// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE's parts: the prototypes' noise, soft clip, decays, resonator
//! rotation and filters, and the per-sample ramp every live coefficient
//! rides (ADR 0381).

use crate::dsp::drum::types::{SampleRate, Seconds};
use crate::hw::BLOCK_SIZE;

/// A block's samples, as a ramp's step divides them.
pub(super) const PER_SAMPLE: f32 = 1.0 / 64.0;
const _: () = assert!(
    BLOCK_SIZE == 64,
    "PER_SAMPLE is a block's samples' reciprocal"
);

/// −80 dB: under it, a hit has rung out (`kernel::FLOOR`'s).
pub(super) const FLOOR: f32 = 1e-4;

/// A ramp's state: the coefficients sit on their target, or step toward
/// it a sample at a time over this block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ramp {
    Still,
    Moving,
}

/// Xorshift32 (Marsaglia, "Xorshift RNGs", JSS 2003), its top 23 bits
/// as a float in −1..1: the prototypes' noise.
#[inline(always)]
pub(super) fn noise(state: &mut u32) -> f32 {
    *state ^= *state << 13_u32;
    *state ^= *state >> 17_u32;
    *state ^= *state << 5_u32;
    f32::from_bits(0x4000_0000 | (*state >> 9_u32)) - 3.0
}

/// A hit's noise state from its seed: never 0, which xorshift holds.
pub(super) const fn seeded(seed: u32) -> u32 {
    seed | 1
}

/// Cubic soft clip: unity slope at 0, flat at ±1 from ±1.5.
#[inline(always)]
pub(super) fn soft(x: f32) -> f32 {
    let x = crate::dsp::clampf(x, -1.5, 1.5);
    x - x * x * x * (4.0 / 27.0)
}

/// The per-sample factor that falls 60 dB in `t`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.parts.t60"))]
pub(super) fn t60(time: Seconds, sr: SampleRate) -> f32 {
    libm::expf(-6.907_755 / (time.get().max(1e-4) * sr.hz()))
}

/// The per-sample factor that falls to 1/e in `t`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.parts.tau"))]
pub(super) fn tau(time: Seconds, sr: SampleRate) -> f32 {
    libm::expf(-1.0 / (time.get().max(1e-5) * sr.hz()))
}

/// The highest a kernel plays: 0.45 of the rate.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.parts.top"))]
fn top(hz: f32, sr: SampleRate) -> f32 {
    crate::dsp::clampf(hz, 0.0, 0.45 * sr.hz())
}

/// The coupled-form ("magic circle") rotation for `hz`: 2 sin(π f / fs)
/// (Gordon & Smith, "A sine generation algorithm for VLSI
/// applications", ICMC 1985).
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.parts.rot"))]
pub(super) fn rot(hz: f32, sr: SampleRate) -> f32 {
    2.0 * libm::sinf(core::f32::consts::PI * top(hz, sr) / sr.hz())
}

/// A one-pole low-pass's coefficient at `hz`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_nimble.parts.low_pass")
)]
pub(super) fn low_pass(hz: f32, sr: SampleRate) -> f32 {
    1.0 - libm::expf(-core::f32::consts::TAU * top(hz, sr) / sr.hz())
}

/// A one-pole high-pass's (a leaky differentiator's) coefficient at `hz`.
#[cfg_attr(
    target_os = "none",
    unsafe(link_section = ".bank2_nimble.parts.high_pass")
)]
pub(super) fn high_pass(hz: f32, sr: SampleRate) -> f32 {
    libm::expf(-core::f32::consts::TAU * top(hz, sr) / sr.hz())
}

/// A one-pole high-pass's state: `y = a (y + x − x₁)`.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct HighPass {
    x1: f32,
    y: f32,
}

impl HighPass {
    #[inline(always)]
    pub(super) fn tick(&mut self, x: f32, coef: f32) -> f32 {
        self.y = coef * (self.y + x - self.x1);
        self.x1 = x;
        self.y
    }
}

/// A damped coupled-form resonator's state: the TR-808's bridged-T,
/// pulsed (Werner, Abel & Smith, "A physically-informed, circuit-bendable,
/// digital model of the Roland TR-808 bass drum circuit", DAFx-14), rung
/// as a magic circle that its decay damps. Struck at cosine 1.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ring {
    sine: f32,
    cosine: f32,
}

impl Ring {
    pub(super) const STRUCK: Ring = Ring {
        sine: 0.0,
        cosine: 1.0,
    };

    /// The next sample at `rotation`, decayed by `decay`.
    #[inline(always)]
    pub(super) fn tick(&mut self, rotation: f32, decay: f32) -> f32 {
        self.sine += rotation * self.cosine;
        self.cosine -= rotation * self.sine;
        self.sine *= decay;
        self.cosine *= decay;
        self.sine
    }

    /// Its energy under −80 dB.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.parts.spent"))]
    pub(super) fn spent(&self) -> bool {
        self.sine * self.sine + self.cosine * self.cosine < FLOOR * FLOOR
    }
}

/// A zero-delay-feedback state-variable filter's band-pass coefficients
/// (Zavalishin, "The Art of VA Filter Design", 2012; Simper's SVF note,
/// Cytomic 2013).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SvfCoefs {
    pub a1: f32,
    pub a2: f32,
    pub a3: f32,
}

impl SvfCoefs {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.parts.band"))]
    pub(super) fn band(hz: f32, res: f32, sr: SampleRate) -> SvfCoefs {
        // tan as sin over cos: both are bank 1's already, where `tanf`
        // would be one more libm routine for NIMBLE alone.
        let x = core::f32::consts::PI * top(hz, sr) / sr.hz();
        let gain = libm::sinf(x) / libm::cosf(x);
        let damping = 1.0 / res.max(0.05);
        let a1 = 1.0 / (1.0 + gain * (gain + damping));
        SvfCoefs {
            a1,
            a2: gain * a1,
            a3: gain * gain * a1,
        }
    }
}

/// The SVF's state.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    /// The band-pass of `x`.
    #[inline(always)]
    pub(super) fn band(&mut self, x: f32, a1: f32, a2: f32, a3: f32) -> f32 {
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        v1
    }
}

/// `ramped! { struct Name { a, b } }`: a kernel's live coefficients, each
/// an `f32` stepped a sample toward its target (`step_to`, `advance`).
macro_rules! ramped {
    ($(#[$meta:meta])* struct $Name:ident { $($(#[$fmeta:meta])* $field:ident),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub(super) struct $Name {
            $($(#[$fmeta])* pub $field: f32,)+
        }

        impl $Name {
            /// No step.
            pub(super) const ZERO: $Name = $Name { $($field: 0.0,)+ };

            /// The step a sample from here to `to` in one block.
            pub(super) fn step_to(&self, to: &$Name) -> $Name {
                $Name { $($field: (to.$field - self.$field) * super::parts::PER_SAMPLE,)+ }
            }

            /// One sample's step.
            #[inline(always)]
            pub(super) fn advance(&mut self, step: &$Name) {
                $(self.$field += step.$field;)+
            }

            /// Its values, in field order: the tests' view of a ramp.
            #[cfg(test)]
            pub(super) fn values(&self) -> impl Iterator<Item = f32> {
                [$(self.$field),+].into_iter()
            }
        }
    };
}

pub(super) use ramped;

/// A kernel's live coefficients: where they are, their step a sample and
/// their target.
#[derive(Clone, Copy, Debug)]
pub(super) struct Live<C> {
    pub now: C,
    pub step: C,
    pub to: C,
    pub ramp: Ramp,
}

/// `turns` (0..1) as a phase increment, a whole turn 2^32: `1 + turns`'s
/// 23 mantissa bits, the top of the turn's 32 (a resolution of 2^-23 of a
/// turn, 6 mHz at 48 kHz).
pub(super) fn turn_bits(turns: f32) -> u32 {
    ((1.0 + turns).to_bits() & 0x007F_FFFF) << 9_u32
}

/// `to` less `from` over a block, the step a sample of a ramp between two
/// increments (wrapping, as their difference is under half a turn).
fn step_bits(from: u32, to: u32) -> u32 {
    let signed = i32::from_ne_bytes(to.wrapping_sub(from).to_ne_bytes());
    u32::from_ne_bytes((signed / 64_i32).to_ne_bytes())
}

/// `N` naive squares (HAT's six, COWBELL's two): each one's phase and
/// increment a sample, a whole turn 2^32, the increment's step a sample
/// (wrapping) while it ramps, and its target.
pub(super) struct Squares<const N: usize> {
    phase: [u32; N],
    inc: [u32; N],
    step: [u32; N],
    to: [u32; N],
}

impl<const N: usize> Squares<N> {
    /// `tick`'s count fits a `u8`: a bank of more squares fails the build.
    const COUNTED: () = assert!(N < 256, "at most 255 squares");

    /// Struck at `phase`, playing `inc`.
    pub(super) const fn new(phase: [u32; N], inc: [u32; N]) -> Squares<N> {
        let () = Self::COUNTED;
        Squares {
            phase,
            inc,
            step: [0; N],
            to: inc,
        }
    }

    /// Their increments ramp to `to` a sample across the next block.
    pub(super) fn retarget(&mut self, to: [u32; N]) {
        self.to = to;
        for ((step, &to), &now) in self.step.iter_mut().zip(&self.to).zip(&self.inc) {
            *step = step_bits(now, to);
        }
    }

    /// A ramp done: on their targets exactly.
    #[inline(always)]
    pub(super) fn land(&mut self) {
        self.inc = self.to;
        self.step = [0; N];
    }

    /// A sample on: how many squares are high (`COUNTED`: no wrap).
    #[inline(always)]
    pub(super) fn tick(&mut self) -> f32 {
        let mut high = 0_u8;
        let squares = self.phase.iter_mut().zip(&mut self.inc).zip(&self.step);
        for ((phase, inc), step) in squares {
            *phase = phase.wrapping_add(*inc);
            *inc = inc.wrapping_add(*step);
            high += u8::from(*phase >= 1_u32 << 31_u32);
        }
        f32::from(high)
    }

    /// Their increments now, their step a sample (its sign kept) and their
    /// targets, in turns: the tests' view of a ramp.
    #[cfg(test)]
    pub(super) fn turns(&self) -> [[f32; N]; 3] {
        let turns = |inc: &u32| (f64::from(*inc) / 4_294_967_296.0) as f32;
        let signed = |step: &u32| {
            (f64::from(i32::from_ne_bytes(step.to_ne_bytes())) / 4_294_967_296.0) as f32
        };
        [
            self.inc.each_ref().map(turns),
            self.step.each_ref().map(signed),
            self.to.each_ref().map(turns),
        ]
    }
}
