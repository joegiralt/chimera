// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::f32::consts::TAU;
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use chimera_hal::BLOCK_SIZE;

use super::loop_parts::{LoopGain, Release, damped};
use super::params::{EASE, Macros, t60};
use super::string::KsString;
use super::{BowedString, string};
use crate::dsp::{clampf, fast_tanh};
use crate::hw::SAMPLE_RATE;
use crate::in_place::uninit_at;

impl BowedString {
    pub(super) fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        let p = slot.as_mut_ptr();
        // SAFETY: `p` is valid and unaliased; the string is built in place
        // and the rest written by value, before `assume_init_mut`.
        unsafe {
            KsString::init_in_place(uninit_at(addr_of_mut!((*p).string)));
            addr_of_mut!((*p).force).write(0.0);
            addr_of_mut!((*p).force_to).write(0.0);
            addr_of_mut!((*p).lift).write(0.0);
            addr_of_mut!((*p).bow_vel).write(0.0);
            addr_of_mut!((*p).vel_scale).write(0.0);
            addr_of_mut!((*p).bowing).write(false);
            addr_of_mut!((*p).written).write(0);
            addr_of_mut!((*p).release).write(Release::HELD);
            addr_of_mut!((*p).hair).write(BowHair::REST);
            addr_of_mut!((*p).tone).write(0.0);
            addr_of_mut!((*p).grip).write(0.0);
            addr_of_mut!((*p).slope).write(BOW_SLOPE);
            addr_of_mut!((*p).slope_to).write(BOW_SLOPE);
            addr_of_mut!((*p).back).write(0.0);
            addr_of_mut!((*p).comb).write(0.0);
            slot.assume_init_mut()
        }
    }

    /// The loop for `freq`: half its period, less the smoothing's delay,
    /// the allpass exact at `freq`; the smoothing's make-up at `freq`.
    pub(super) fn tune(&mut self, freq: f32, sample_rate: u32) {
        let (period, _, w) = string::loop_at(freq, sample_rate);
        self.hair = self.hair.tuned(freq, w);
        let period = period + self.grip * (unlocked(period) - period);
        self.string
            .set_period_inverting(0.5 * period, BowHair::DELAY, w);
    }
}

/// The share of `unlocked`'s move a bow of this effective force (FORCE
/// at the note's velocity, `bow_force`) and SPEED takes, as measured:
/// all from INIT's v100, 0.447, to FORCE 0.5 at v127, 0.55; none at 0.3
/// and under, where the stick-slip is too soft to lock, nor at 0.8 and
/// over, whose windows are others; none at SPEED 0.1, where a slow bow
/// already runs sharp, all from INIT's 0.5.
pub(super) fn grip(force: f32, speed: f32) -> f32 {
    let f = ((force - 0.3) / (0.447 - 0.3)).min((0.8 - force) / (0.8 - 0.55));
    clampf(f, 0.0, 1.0) * clampf((speed - 0.1) / 0.4, 0.0, 1.0)
}

/// Periods under this, samples (C6 up), lean toward a whole number: the
/// stick-slip locks a period within `UNDER` below or `OVER` above one to
/// it, up to 6.3 cents off.
const LOCKS_UNDER: f32 = 48.0;
/// The lock's reach either side of a whole period, samples, measured at
/// C6 to C7 (a request swept in cents against the pitch heard).
const UNDER: f32 = 0.18;
const OVER: f32 = 0.33;
/// Nearer a whole period than this the lock is heard under 4 cents: left.
const NEAR: f32 = 0.05;

/// `period` moved to the edge of a whole period's lock when inside it:
/// there the stick-slip is pulled back toward `period`, which it then
/// plays within 1 cent (measured: C6 +2 cents asked, D6 +2, G#6 +4, A6
/// −3, C7 +8). Longer periods, and those nearly whole, as they are.
fn unlocked(period: f32) -> f32 {
    if period >= LOCKS_UNDER {
        return period;
    }
    let n = libm::roundf(period);
    let d = period - n;
    if d > NEAR && d < OVER {
        n + OVER
    } else if d < -NEAR && d > -UNDER {
        n - UNDER
    } else {
        period
    }
}

/// The bowed loop's smoothing, a binomial on what the bow pushes: linear
/// phase, so every partial is delayed alike, and the stick-slip's corner,
/// spread over a few samples, times the period between them. Without it
/// the period locked to whole samples, 26 cents sharp at C7. `[1, 2, 1]/4`
/// under `NARROW_HZ`, where it is enough, so low notes keep the one-loop
/// bow's edge; `[1, 6, 15, 20, 15, 6, 1]/64` from `WIDE_HZ`; between them
/// a crossfade, both centred 3 samples back, so no neighbouring notes
/// step. Its gain at f0 is made up, so DAMP sets the ring.
#[derive(Clone, Copy)]
pub(super) struct BowHair {
    /// The last six samples pushed, newest first.
    past: [f32; 6],
    /// The seven taps' share.
    wide: f32,
    /// Over its gain at f0.
    norm: f32,
}

impl BowHair {
    pub(super) const REST: Self = Self {
        past: [0.0; 6],
        wide: 0.0,
        norm: 1.0,
    };
    /// Its delay, samples.
    const DELAY: f32 = 3.0;
    /// The crossfade's ends, Hz: A4 to D#5.
    const NARROW_HZ: f32 = 440.0;
    const WIDE_HZ: f32 = 622.0;
    /// The least gain at f0 made up: seven taps' at C7.
    const LEAST: f32 = 0.94;

    /// For `freq` Hz, `w` rad/sample, its history kept.
    pub(super) fn tuned(self, freq: f32, w: f32) -> Self {
        let half = 0.5 * (1.0 + libm::cosf(w));
        let t = clampf(
            libm::log2f(freq / Self::NARROW_HZ) / libm::log2f(Self::WIDE_HZ / Self::NARROW_HZ),
            0.0,
            1.0,
        );
        let wide = t * t * (3.0 - 2.0 * t);
        let gain = (1.0 - wide) * half + wide * half * half * half;
        Self {
            wide,
            // Past C7 the loop is too short to make up: it rings shorter.
            norm: 1.0 / gain.max(Self::LEAST),
            ..self
        }
    }

    /// Its gain at `w` rad/sample, made up: for the tests.
    #[cfg(test)]
    pub(super) fn response(&self, w: f32) -> f32 {
        let half = 0.5 * (1.0 + libm::cosf(w));
        ((1.0 - self.wide) * half + self.wide * half * half * half) * self.norm
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let [a, b, c, d, e, f] = self.past;
        self.past = [x, a, b, c, d, e];
        let narrow = (b + 2.0 * c + d) * 0.25;
        let wide = (x + f + 6.0 * (a + e) + 15.0 * (b + d) + 20.0 * c) * (1.0 / 64.0);
        (narrow + self.wide * (wide - narrow)) * self.norm
    }
}

/// SPEED 1's bow velocity; SPEED 0.5 is the old `BOW_VELOCITY · 0.3`.
pub(super) const BOW_SPEED: f32 = 0.3;
/// FORCE's and SPEED's easing a sample: about the macros' `EASE` a block.
const BOW_EASE: f32 = EASE / BLOCK_SIZE as f32;
/// The bowed loop's gain per pass, until the lift ramps it to DAMP's.
pub(super) const BOW_GAIN: LoopGain = LoopGain::TOP;
/// BRIGHT 0's low-pass side taps on the bowed loop: the most |H| ≤ 1
/// allows. The bow's stick-slip keeps it gentle.
const BOW_LP: f32 = 0.5;
/// POS over which the bow point's comb fades in from the loop's tap alone.
const BOW_POS_MIN: f32 = 0.03;
/// Loop passes a period: the loop is half the string and inverts each
/// pass, as a string's reflections do, so it sounds f0. The one-loop bow's
/// stick-slip ran a period of two passes, an octave down (UAT 2026-09-30).
pub(super) const BOW_LOOPS: f32 = 2.0;

/// The friction curve's slope at FORCE 0.5, INIT's: the one-loop bow's.
const BOW_SLOPE: f32 = 8.0;

/// FORCE's friction slope: `BOW_SLOPE` at 0.5, halved at 0 and doubled at
/// 1, so a harder bow grips sharper and its corner, and tone, brighten.
pub(super) fn friction_slope(force: f32) -> f32 {
    BOW_SLOPE * libm::expf(core::f32::consts::LN_2 * 2.0 * (force - 0.5))
}

/// The bowed loop's low-pass side taps: INIT's BRIGHT's, fixed. BRIGHT in
/// the loop sharpened the stick-slip's corner, darker read brighter.
const BOW_LOOP_LP: f32 = BOW_LP * (1.0 - 0.3);
/// BRIGHT under INIT's 0.3 closes the output's one-pole to this corner
/// at 0, Hz.
const BOW_DARK_HZ: f32 = 1000.0;

/// A lifted bow's loop at `f0` Hz, `w` rad/sample: its low-pass and
/// DAMP's gain, the low-pass's loss at f0 made up (`damped`).
pub(super) fn lifted(m: &Macros, (f0, w): (f32, f32)) -> (f32, LoopGain) {
    damped(t60(m.damp), (BOW_LOOPS * f0, w), BOW_LOOP_LP)
}

/// BRIGHT on the bow's output: the taps' 3-tap low-pass, `BOW_LP·(1 −
/// BRIGHT)` as the loop's was, and under INIT's 0.3 a one-pole whose pole
/// runs from 0 there to `BOW_DARK_HZ`'s at 0: `(taps' c, one-pole a)`.
fn bow_tone(bright: f32) -> (f32, f32) {
    let open = (bright / 0.3).min(1.0);
    let pole = libm::expf(-TAU * BOW_DARK_HZ / SAMPLE_RATE as f32) * (1.0 - open);
    (BOW_LP * (1.0 - bright), 1.0 - pole)
}

/// A bow point `at` samples back, `at >= 2`: its whole samples and
/// fraction, without a `floorf` (positive, so the cast truncates as floor).
#[inline(always)]
fn split_back(at: f32) -> (usize, f32) {
    let i = at as usize;
    (i, at - i as f32)
}

/// The bow on its string: a half-length loop that inverts each pass
/// (`BOW_LOOPS`) through `BowHair`. DAMP rings the lifted bow, BRIGHT
/// low-passes the output (`bow_tone`), POS combs the output at the bow
/// point, fading in over `BOW_POS_MIN`. The loop and the friction read
/// the one tap, so the pitch holds: a friction reading POS's second tap
/// bows a second loop, which takes the pitch. The tap's place is set once
/// a block.
#[inline(never)]
pub(super) fn render_bowed(
    b: &mut BowedString,
    output: &mut [f32; BLOCK_SIZE],
    m: &Macros,
    (f0, w0, vel_to): (f32, f32, f32),
) {
    // The lock correction follows the bow as it is now, FORCE and SPEED
    // eased: re-taken each block, the loop re-split when it moves (only
    // where it locks, `LOCKS_UNDER`).
    if b.bowing && f0 * LOCKS_UNDER > SAMPLE_RATE as f32 {
        let g = grip(b.force, b.bow_vel / BOW_SPEED);
        if g != b.grip {
            b.grip = g;
            b.tune(f0, SAMPLE_RATE);
        }
    }
    // Lifted, DAMP's ring, which `Release::gain` never lets rise; bowed, the top.
    let (c, held) = if b.bowing {
        (BOW_LOOP_LP, BOW_GAIN)
    } else {
        lifted(m, (f0, w0))
    };
    let (co, a) = bow_tone(m.bright);
    // The bow point a third of the half-loop from the tap at POS 1: its
    // comb nulls the 3rd, 9th and 15th partials, the string bowed a third
    // of the way along (the loop sounds odd partials only).
    let d = b.string.delay() as f32;
    let back = (d - m.pos * d / 3.0).max(2.0);
    let comb = 0.5 * (m.pos / BOW_POS_MIN).min(1.0);
    // A moved bow point glides across the block, a step a sample; a still
    // one is set once. A note's first block takes it whole.
    let (from, comb_from) = if b.back > 0.0 {
        (b.back, b.comb)
    } else {
        (back, comb)
    };
    (b.back, b.comb) = (back, comb);
    let moving = from != back || comb_from != comb;
    let step = 1.0 / BLOCK_SIZE as f32;
    let mut point = split_back(back);
    let mut comb = comb;
    // The loop's state in locals: the ring's stores would otherwise make
    // every field reload and store each sample. Written back after.
    let (mut force, mut slope, mut bow_vel_now) = (b.force, b.slope, b.bow_vel);
    let (force_to, slope_to, lift, bowing) = (b.force_to, b.slope_to, b.lift, b.bowing);
    let (mut tone, mut written, mut hair, mut release) = (b.tone, b.written, b.hair, b.release);
    let comb_to = b.comb;
    let string = &mut b.string;
    for (k, s) in output.iter_mut().enumerate() {
        if moving {
            let t = (k + 1) as f32 * step;
            let at = from + t * (back - from);
            point = split_back(at);
            comb = comb_from + t * (comb_to - comb_from);
        }
        if bowing {
            // At its target, no bit moves.
            force += BOW_EASE * (force_to - force);
            slope += BOW_EASE * (slope_to - slope);
            bow_vel_now += BOW_EASE * (vel_to - bow_vel_now);
        } else if force > force_to {
            force = (force - lift).max(force_to);
        }
        let bow_vel = if force > 0.001 { bow_vel_now } else { 0.0 };
        let gain = release.gain(held);
        let (x, xo, y) = string.bow_taps(written, (c, co), point);
        // The bow point's nulls, heard: outside the loop, so the pitch holds.
        let out = xo + comb * (y - xo);
        tone = if a < 1.0 {
            tone + a * (out - tone)
        } else {
            out
        };
        *s = tone;
        // Stick-slip: a small |Δv| sticks (energy in), a large one slips.
        let friction = force * 4.0 * fast_tanh((bow_vel - x) * slope);
        // Inverted each pass: two passes a period. Bounded: `x` under a
        // gain below 1, a bounded push, then `tanh`; once the bow is off,
        // linear, so DAMP's ring is its T60 at any level.
        let feedback = -x * gain.get() + friction * 0.4;
        let v = if force > 0.0 {
            fast_tanh(feedback)
        } else {
            feedback
        };
        if written == 0 {
            // A note's first push is its first pass's tap (private #206): the
            // smoothing starts as if held at it, not 3 samples of silence.
            hair.past = [v; 6];
        }
        let y = hair.process(v);
        string.ring_push(y);
        written = written.saturating_add(1);
    }
    (b.force, b.slope, b.bow_vel) = (force, slope, bow_vel_now);
    (b.tone, b.written, b.hair, b.release) = (tone, written, hair, release);
}
