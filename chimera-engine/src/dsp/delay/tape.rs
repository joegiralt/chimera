// Copyright (C) 1993 Sun Microsystems, Inc.; Copyright (c) 2005-2020 Rich Felker, et al.;
// Copyright (c) 2018 Jorge Aparicio (tanhf, expm1f via musl and libm; notices below)
// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later AND MIT AND SunPro

//! TAPE's sample loop and the TYPE's dispatch, bank 2's (ADR 0213):
//! `TapeDelay::run` calls `run` through the door.

#[cfg(any(feature = "bank2", not(target_os = "none")))]
use super::DelayType;
use super::sync::Slide;
use super::{
    DelayParams, Eased, FLUTTER_SAMPLES, MAX_DELAY_SAMPLES, TIME_FADE, Tap, TapeDelay, WOW_SAMPLES,
    read, to_line,
};
use crate::dsp::clampf;
use crate::dsp::ease::{at, step_of};
use crate::dsp::fx_bus::awake::Rest;
use crate::dsp::rev::sync::Tempo;
use chimera_hal::BLOCK_SIZE;

/// The door's entry (`DelayDoor::run`): one block of the delay. GRAIN, or
/// TAPE fading back from it, goes on to `grain::run`; a firmware build
/// without bank 2 has no room for GRAIN and plays TAPE (ADR 0202).
/// Whether `buf` is known all +0: the idle skip's (private #793).
#[inline(never)]
pub fn run(
    d: &mut TapeDelay,
    buf: &mut [f32; BLOCK_SIZE],
    params: &DelayParams,
    tempo: Tempo,
    sample_rate: u32,
    insert: bool,
) -> bool {
    if d.rest == Rest::Held {
        buf.fill(0.0);
        return true;
    }
    #[cfg(any(feature = "bank2", not(target_os = "none")))]
    if params.kind() == DelayType::Grain || d.grain.share != crate::dsp::Unit::ZERO {
        // GRAIN writes the line its own way: TAPE's count starts again.
        (d.zeros, d.rest) = (0, Rest::Awake);
        super::grain::run(d, buf, params, tempo, sample_rate, insert);
        return false;
    }
    // TIME, the knob's or SYNC's note (ADR 0302), and the head set toward
    // it: a crossfade's start, or a tempo change's glide.
    let (tap, slide) = super::sync::aim(d, params, tempo, sample_rate);
    let e = d.eased(params, sample_rate);
    if let Some(s) = slide {
        let idle = super::sync::settle(d, buf, &tap, &e);
        d.rest = Rest::after(idle);
        if idle {
            d.time = s.lands;
            return true;
        }
        super::sync::glide(d, buf, &tap, e, s, insert);
        return false;
    }
    if d.fade == 0 && !e.moving() && idle(d, buf, &tap, &e, insert, sample_rate) {
        // The block `span` would play, every bit of it: the transport moves
        // as each sample moves it; the line, its filter and the return
        // (the send's own +0s) stay as they are.
        for _ in 0..BLOCK_SIZE {
            d.transport.advance(&tap);
        }
        run_on(d);
        d.rest = Rest::Resting;
        return true;
    }
    let idle = super::sync::settle(d, buf, &tap, &e);
    d.rest = Rest::after(idle);
    if idle {
        return true;
    }
    match (d.fade > 0, e.moving()) {
        (false, false) => span::<false, false, false>(d, buf, &tap, e, Slide::STILL, insert),
        (false, true) => span::<false, true, false>(d, buf, &tap, e, Slide::STILL, insert),
        (true, false) => span::<true, false, false>(d, buf, &tap, e, Slide::STILL, insert),
        (true, true) => span::<true, true, false>(d, buf, &tap, e, Slide::STILL, insert),
    }
    false
}

/// Whether a steady, unfaded block of `span` would leave everything but the
/// transport and the write head as it is (private #793): the send all +0, the line
/// all zero (`zeros`), so the head reads +0 at any finite delay; the tone's
/// state a fixed point of its one-pole on that +0, and the write it then
/// makes, `to_line` of the send plus its saturated feedback, 0; and the
/// return +0, which the send's +0s already are. Each test is `span`'s own
/// arithmetic on those values.
#[inline(always)]
fn idle(
    d: &TapeDelay,
    buf: &[f32; BLOCK_SIZE],
    tap: &Tap,
    e: &Eased,
    insert: bool,
    fs: u32,
) -> bool {
    if !crate::dsp::may_skip()
        || !line_zero(d)
        || !crate::dsp::all_pos_zero(buf)
        || fs == 0
        || !(tap.base.is_finite() && tap.wow.is_finite() && tap.flutter.is_finite())
        || !d.time.is_finite()
        || !d.transport.is_finite()
    {
        return false;
    }
    let lp = d.lp_state;
    let c = lp_coef(e.tone.0);
    if !lp.is_finite() || (lp + c * (0.0 - lp)).to_bits() != lp.to_bits() {
        return false;
    }
    let g = 1.0 + e.saturation.0 * 3.0;
    let saturated = tanhf(lp * g) * (1.0 / g);
    let mix = e.mix.0;
    let dry_gain = if insert { 1.0 - mix } else { 0.0 };
    to_line(0.0 + saturated * e.feedback.0) == 0 && (0.0 * dry_gain + 0.0 * mix).to_bits() == 0
}

/// The line is known all zero.
#[inline(always)]
pub(super) fn line_zero(delay: &TapeDelay) -> bool {
    delay.zeros >= MAX_DELAY_SAMPLES as u32
}

/// A skipped block's write head and zeros.
#[inline(always)]
pub(super) fn run_on(delay: &mut TapeDelay) {
    delay.write_pos += BLOCK_SIZE;
    if delay.write_pos >= MAX_DELAY_SAMPLES {
        delay.write_pos -= MAX_DELAY_SAMPLES;
    }
    delay.zeros = delay.zeros.saturating_add(BLOCK_SIZE as u32);
    crate::dsp::skipped(crate::dsp::Skip::Delay);
}

/// A block of TIME's crossfade, over on the next head once none is left.
#[inline(always)]
pub(super) fn fade_on(delay: &mut TapeDelay) {
    delay.fade -= BLOCK_SIZE as u16;
    if delay.fade == 0 {
        delay.time = delay.next;
    }
}

/// TONE's low-pass coefficient in the feedback (higher, brighter).
#[inline(always)]
pub(super) fn lp_coef(tone: f32) -> f32 {
    0.2 + tone * 0.75
}

/// The block: `FADE` while a TIME crossfade runs, `RAMP` while any
/// eased setting moves (each ramps from its `.0` to its `.1`; one
/// that isn't moving ramps by 0, so plays its value), `GLIDE` while the
/// head moves along `slide` (`sync::glide`'s alone).
#[inline(always)]
pub(super) fn span<const FADE: bool, const RAMP: bool, const GLIDE: bool>(
    d: &mut TapeDelay,
    buf: &mut [f32; BLOCK_SIZE],
    tap: &Tap,
    e: Eased,
    slide: Slide,
    insert: bool,
) {
    let ramp = |v: (f32, f32)| (v.0, step_of(v, BLOCK_SIZE));
    let lp_coeff = ramp((lp_coef(e.tone.0), lp_coef(e.tone.1)));
    let gain = |s: f32| 1.0 + s * 3.0;
    let (g0, g1) = (gain(e.saturation.0), gain(e.saturation.1));
    let sat_gain = ramp((g0, g1));
    // Once a block: the loop multiplies, never divides (within 1 ulp).
    // Ramped, the inverse is linear between the ends: still at most 1.
    let sat_inv = ramp((1.0 / g0, 1.0 / g1));
    let (m, f, mech) = (ramp(e.mix), ramp(e.feedback), ramp(e.mechanics));
    // MECHANICS at 1: ramped, the transport's offsets × its depth.
    let unit = Tap {
        wow: WOW_SAMPLES,
        flutter: FLUTTER_SAMPLES,
        ..*tap
    };
    let now = |(v, step): (f32, f32), i: usize| if RAMP { at(v, step, i) } else { v };
    let top = (MAX_DELAY_SAMPLES - 2) as f32;

    // The loop's state in locals: the stores into the line cannot then
    // make the compiler reload and store it every sample.
    let (mut transport, mut write_pos, mut lp_state) = (d.transport, d.write_pos, d.lp_state);
    let (time, next) = (d.time, d.next);
    let curve = slide.curve();
    // From the old head to the new, linearly: the new head's weight.
    let dt = 1.0 / f32::from(TIME_FADE);
    let mut t = 1.0 - f32::from(d.fade) * dt;
    // Every write ORed: 0 if the block wrote only zeros.
    let mut written = 0i16;
    for (i, s) in buf.iter_mut().enumerate() {
        let dry = *s;

        let (wow, flutter) = if RAMP {
            let ((w, f), depth) = (transport.offsets(&unit), now(mech, i));
            (w * depth, f * depth)
        } else {
            transport.offsets(tap)
        };
        let head = |base: f32| clampf(base + wow + flutter, 1.0, top);
        let time = if GLIDE {
            // The head's speed ramps across the block: no kink.
            let n = (i + 1) as f32;
            time + (curve.0 + curve.1 * n) * n
        } else {
            time
        };
        let mut delayed = read(&d.buffer, write_pos, head(time));
        if FADE {
            delayed += (read(&d.buffer, write_pos, head(next)) - delayed) * t;
            t += dt;
        }

        // Tone: one-pole LP in feedback path (tape loses highs each pass)
        lp_state += now(lp_coeff, i) * (delayed - lp_state);
        let filtered = lp_state;

        // Tape saturation in the feedback path, always on (ADR 0038): at
        // SAT 0 the loop is otherwise linear with unity DC gain, so FDBK
        // 1 grows without bound. Bounded by 1 / gain, the write stays
        // within |dry| + FDBK: ±2.0, the line's full scale, at a unity
        // send.
        let saturated = tanhf(filtered * now(sat_gain, i)) * now(sat_inv, i);

        // Write: input + feedback
        let w = to_line(dry + saturated * now(f, i));
        d.buffer[write_pos] = w;
        written |= w;
        write_pos += 1;
        if write_pos == MAX_DELAY_SAMPLES {
            write_pos = 0;
        }

        // Mix
        let mix = now(m, i);
        let dry_gain = if insert { 1.0 - mix } else { 0.0 };
        *s = dry * dry_gain + delayed * mix;
    }
    (d.transport, d.write_pos, d.lp_state) = (transport, write_pos, lp_state);
    d.zeros = if written == 0 {
        d.zeros.saturating_add(BLOCK_SIZE as u32)
    } else {
        0
    };
    if FADE {
        fade_on(d);
    }
}

// `tanhf` and `expm1f` below are libm 0.2.16's (rust-lang/libm, MIT OR
// Apache-2.0), from musl, from FreeBSD's msun `s_tanhf.c` and
// `s_expm1f.c`:
//
// ====================================================
// Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
//
// Developed at SunPro, a Sun Microsystems, Inc. business.
// Permission to use, copy, modify, and distribute this
// software is freely granted, provided that this notice
// is preserved.
// ====================================================
//
// Conversion to float by Ian Lance Taylor, Cygnus Support, ian@cygnus.com.
//
// libm: Copyright (c) 2018 Jorge Aparicio. musl: Copyright © 2005-2020
// Rich Felker, et al. Both under the MIT licence (libm also under
// Apache-2.0; MIT is taken here):
//
// Permission is hereby granted, free of charge, to any person obtaining
// a copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to
// permit persons to whom the Software is furnished to do so, subject to
// the following conditions:
//
// The above copyright notice and this permission notice shall be
// included in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
// EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
// IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
// CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
// TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
// SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

/// `libm::tanhf`, the same operations in the same order, inlined into the
/// loop: bit for bit libm's at every input (`tanh_is_libms`), without the
/// call, its register spills and its flag-raising stores (private #793). Those
/// stores (`force_eval!`) change no value and are left out.
#[inline(always)]
fn tanhf(mut x: f32) -> f32 {
    let mut ix = x.to_bits();
    let sign = (ix >> 31) != 0;
    ix &= 0x7fffffff;
    x = f32::from_bits(ix);
    let w = ix;
    let tt = if w > 0x3f0c9f54 {
        // |x| > log(3)/2 ~= 0.5493 or NaN
        if w > 0x41200000 {
            // |x| > 10
            1. + 0. / x
        } else {
            let t = expm1f(2. * x);
            1. - 2. / (t + 2.)
        }
    } else if w > 0x3e82c578 {
        // |x| > log(5/3)/2 ~= 0.2554
        let t = expm1f(2. * x);
        t / (t + 2.)
    } else if w >= 0x00800000 {
        // |x| >= 0x1p-126
        let t = expm1f(-2. * x);
        -t / (t + 2.)
    } else {
        // |x| is subnormal
        x
    };
    if sign { -tt } else { tt }
}

/// `libm::expm1f` as `tanhf` needs it, the same operations in the same order.
/// Its constants as libm writes them, each the same `f32`.
#[inline(always)]
#[expect(
    clippy::excessive_precision,
    reason = "the reference expm1f's digits, as written"
)]
fn expm1f(mut x: f32) -> f32 {
    const LN2_HI: f32 = 6.9313812256e-01; // 0x3f317180
    const LN2_LO: f32 = 9.0580006145e-06; // 0x3717f7d1
    const INV_LN2: f32 = 1.4426950216e+00; // 0x3fb8aa3b
    const Q1: f32 = -3.3333212137e-2; // -0x888868.0p-28
    const Q2: f32 = 1.5807170421e-3; //  0xcf3010.0p-33
    let x1p127 = f32::from_bits(0x7f000000);
    let mut hx = x.to_bits();
    let sign = (hx >> 31) != 0;
    hx &= 0x7fffffff;
    // Huge and non-finite arguments.
    if hx >= 0x4195b844 {
        // |x| >= 27·ln2
        if hx > 0x7f800000 {
            return x;
        }
        if sign {
            return -1.;
        }
        if hx > 0x42b17217 {
            // x > log(FLT_MAX)
            x *= x1p127;
            return x;
        }
    }
    let k: i32;
    let hi: f32;
    let lo: f32;
    let mut c = 0f32;
    // Argument reduction.
    if hx > 0x3eb17218 {
        // |x| > 0.5·ln2
        if hx < 0x3F851592 {
            // and |x| < 1.5·ln2
            if !sign {
                hi = x - LN2_HI;
                lo = LN2_LO;
                k = 1;
            } else {
                hi = x + LN2_HI;
                lo = -LN2_LO;
                k = -1;
            }
        } else {
            k = (INV_LN2 * x + (if sign { -0.5 } else { 0.5 })) as i32;
            let t = k as f32;
            hi = x - t * LN2_HI; // t·ln2_hi is exact here
            lo = t * LN2_LO;
        }
        x = hi - lo;
        c = (hi - x) - lo;
    } else if hx < 0x33000000 {
        // |x| < 2^-25
        return x;
    } else {
        k = 0;
    }
    // x is now in the primary range.
    let hfx = 0.5 * x;
    let hxs = x * hfx;
    let r1 = 1. + hxs * (Q1 + hxs * Q2);
    let t = 3. - r1 * hfx;
    let mut e = hxs * ((r1 - t) / (6. - x * t));
    if k == 0 {
        // c is 0
        return x - (x * e - hxs);
    }
    e = x * (e - c) - c;
    e -= hxs;
    // exp(x) ~ 2^k (x_reduced - e + 1)
    if k == -1 {
        return 0.5 * (x - e) - 0.5;
    }
    if k == 1 {
        if x < -0.25 {
            return -2. * (e - (x + 0.5));
        }
        return 1. + 2. * (x - e);
    }
    let twopk = f32::from_bits(((0x7f + k) << 23) as u32); // 2^k
    if !(0..=56).contains(&k) {
        // suffice to return exp(x)-1
        let mut y = x - e + 1.;
        if k == 128 {
            y = y * 2. * x1p127;
        } else {
            y *= twopk;
        }
        return y - 1.;
    }
    let uf = f32::from_bits(((0x7f - k) << 23) as u32); // 2^-k
    if k < 23 {
        (x - e + (1. - uf)) * twopk
    } else {
        (x - (e + uf) + 1.) * twopk
    }
}

#[cfg(test)]
mod tests {
    use super::super::{DelayParams, MAX_DELAY_SAMPLES, TapeDelay};
    use super::{run, tanhf};
    use crate::dsp::NEVER_SKIP;
    use chimera_hal::BLOCK_SIZE;
    use core::sync::atomic::Ordering;
    extern crate std;
    use std::boxed::Box;

    /// One steady block on a +0 send over a zero line with the tone's state
    /// at `lp`, with the idle skip allowed or not: what it leaves.
    fn block(lp: f32, skip: bool) -> (Box<TapeDelay>, [u32; BLOCK_SIZE]) {
        let mut d = Box::new(TapeDelay::new());
        (d.lp_state, d.zeros) = (lp, MAX_DELAY_SAMPLES as u32);
        let mut buf = [0.0; BLOCK_SIZE];
        let _held = crate::dsp::SkipLock::take();
        NEVER_SKIP.store(!skip, Ordering::Relaxed);
        run(
            &mut d,
            &mut buf,
            &DelayParams::DEFAULT,
            crate::dsp::rev::sync::Tempo::DEFAULT,
            chimera_hal::SAMPLE_RATE,
            false,
        );
        NEVER_SKIP.store(false, Ordering::Relaxed);
        (d, buf.map(f32::to_bits))
    }

    /// The skip leaves what the full block leaves: at rest, and with a tone
    /// state that isn't yet its one-pole's fixed point, which it must not
    /// skip.
    #[test]
    fn the_idle_skip_is_the_full_block() {
        for lp in [0.0, 1.0e-30, -3.0e-6] {
            let ((a, ba), (b, bb)) = (block(lp, true), block(lp, false));
            assert_eq!(ba, bb, "{lp}");
            assert_eq!(a.lp_state.to_bits(), b.lp_state.to_bits(), "{lp}");
            assert_eq!(a.transport, b.transport, "{lp}");
            assert_eq!((a.write_pos, a.zeros), (b.write_pos, b.zeros), "{lp}");
            assert!(a.buffer == b.buffer, "{lp}");
        }
    }

    fn check(bits: u32) {
        let x = f32::from_bits(bits);
        assert_eq!(tanhf(x).to_bits(), libm::tanhf(x).to_bits(), "{bits:#x}");
    }

    /// Every 61st f32, and every one in the range a tape loop meets most.
    #[test]
    #[cfg_attr(miri, ignore = "a sweep, no unsafe: hours under Miri")]
    fn tanh_is_libms() {
        for bits in (0..=u32::MAX).step_by(61) {
            check(bits);
        }
        for bits in 0x3e00_0000..0x4120_0000u32 {
            check(bits);
            check(bits | 0x8000_0000);
        }
    }

    /// All 2³² f32: `cargo test --release -p chimera-engine -- --ignored tanh_is_libms_everywhere`.
    #[test]
    #[ignore]
    fn tanh_is_libms_everywhere() {
        for bits in 0..=u32::MAX {
            check(bits);
        }
    }
}
