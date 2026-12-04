// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! BODY on STRING and SYMP: three fixed resonances on the output, outside
//! the loop, so they colour the note without moving it (private #10, ADR 0056).

use chimera_hal::BLOCK_SIZE;

use super::live::{BLOCK_SHARE, Move};
use super::rings::Svf;

/// BODY's dry and wet gains (`Body::mix`).
#[derive(Clone, Copy)]
pub struct BodyMix {
    dry: f32,
    wet: f32,
}

impl BodyMix {
    /// BODY above 0: the band-passes run.
    pub fn runs(&self) -> bool {
        self.wet != 0.0
    }
}

/// Each resonance: Hz, Q, gain.
pub const BODY_MODES: [(f32, f32, f32); 3] =
    [(102.0, 3.0, 1.0), (236.0, 4.0, 0.7), (517.0, 3.0, 0.5)];

#[derive(Clone, Copy)]
pub struct Body {
    modes: [Svf; 3],
}

impl Body {
    /// Tuned at `sample_rate`, once: the resonances are fixed.
    pub fn new(sample_rate: u32) -> Self {
        let mut modes: [Svf; 3] = core::array::from_fn(|_| Svf::new());
        for (m, (hz, q, _)) in modes.iter_mut().zip(BODY_MODES) {
            m.set(hz / sample_rate as f32, q);
        }
        Self { modes }
    }

    /// Silent, as at a note-on.
    pub fn reset(&mut self) {
        for m in &mut self.modes {
            m.reset();
        }
    }

    /// BODY `amount`'s dry and wet gains, `(x + amount·wet) / (1 +
    /// amount/2)` as two products: once a block, not a divide a sample.
    pub fn mix(amount: f32) -> BodyMix {
        let n = 1.0 / (1.0 + 0.5 * amount);
        BodyMix {
            dry: n,
            wet: amount * n,
        }
    }

    /// The three resonances of `x`, each peaking at its gain.
    #[inline(always)]
    fn resonate(&mut self, x: f32) -> f32 {
        let mut wet = 0.0;
        for (m, (_, _, g)) in self.modes.iter_mut().zip(BODY_MODES) {
            wet += g * m.process_bp_normalized(x);
        }
        wet
    }

    /// `x` through the body at `mix`. Each band-pass peaks at its gain,
    /// and the sum is scaled back so the loudest peak stays under 2.
    #[inline]
    pub fn process(&mut self, x: f32, mix: BodyMix) -> f32 {
        if !mix.runs() {
            return x;
        }
        let wet = self.resonate(x);
        mix.dry * x + mix.wet * wet
    }

    /// `process` over `buf` while BODY moves, its mix ramped over the block
    /// and its state held in registers. At 0 the resonances are cleared, so
    /// a later turn up starts from silence.
    #[inline(never)]
    pub(super) fn glide(&mut self, buf: &mut [f32; BLOCK_SIZE], moved: Move) {
        let (mut mix, to) = (Self::mix(moved.from), Self::mix(moved.to));
        let dry = (to.dry - mix.dry) * BLOCK_SHARE;
        let wet = (to.wet - mix.wet) * BLOCK_SHARE;
        let mut body = *self;
        for x in buf {
            (mix.dry, mix.wet) = (mix.dry + dry, mix.wet + wet);
            *x = mix.dry * *x + mix.wet * body.resonate(*x);
        }
        *self = body;
        if moved.to <= 0.0 {
            self.reset();
        }
    }

    /// `process` over `buf`, in place, its state held in registers.
    pub fn process_block(&mut self, buf: &mut [f32], mix: BodyMix) {
        if !mix.runs() {
            return;
        }
        let mut b = *self;
        for x in buf {
            *x = b.process(*x, mix);
        }
        *self = b;
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    const SR: u32 = crate::hw::SAMPLE_RATE;

    fn impulse_response(amount: f32) -> Vec<f32> {
        let mut b = Body::new(SR);
        (0..16_384)
            .map(|n| b.process(if n == 0 { 1.0 } else { 0.0 }, Body::mix(amount)))
            .collect()
    }

    /// |H| at `hz`, from the impulse response.
    fn gain_at(h: &[f32], hz: f64) -> f64 {
        let w = core::f64::consts::TAU * hz / SR as f64;
        let (re, im) = h.iter().enumerate().fold((0.0, 0.0), |(re, im), (n, &x)| {
            let t = w * n as f64;
            (re + x as f64 * t.cos(), im - x as f64 * t.sin())
        });
        re.hypot(im)
    }

    #[test]
    #[cfg_attr(miri, ignore = "a sweep, no unsafe: hours under Miri")]
    fn body_gain_is_bounded() {
        let h = impulse_response(1.0);
        let mut peak: f64 = 0.0;
        for k in 0..=600 {
            let hz = 20.0 * 1000f64.powf(k as f64 / 600.0);
            peak = peak.max(gain_at(&h, hz));
        }
        assert!(peak <= 2.0, "peak {peak}");
        // It colours: the first resonance stands above the dry level.
        assert!(gain_at(&h, 102.0) > 1.2, "{}", gain_at(&h, 102.0));
    }

    /// A turn to 0 leaves the resonances silent: a later turn up of a silent
    /// string rings nothing left over from before.
    #[test]
    fn a_turn_to_zero_clears_the_resonances() {
        let mut body = Body::new(SR);
        let ring = |x: f32| [x; BLOCK_SIZE];
        body.process_block(&mut ring(1.0), Body::mix(1.0));
        body.glide(
            &mut ring(1.0),
            Move {
                from: 1e-3,
                to: 0.0,
            },
        );
        let mut up = ring(0.0);
        body.glide(&mut up, Move { from: 0.0, to: 1.0 });
        assert!(up.iter().all(|&x| x == 0.0), "{up:?}");
    }

    /// A moving BODY's dry gain is a straight ramp over its block, from
    /// where it was to where it goes: DC, which no resonance passes.
    #[test]
    fn a_moving_bodys_gain_is_a_ramp() {
        let mut body = Body::new(SR);
        let mut out = [1e-3_f32; BLOCK_SIZE];
        // the resonances held silent: only the dry gain
        body.modes = [Svf::new(); 3];
        body.glide(&mut out, Move { from: 0.0, to: 1.0 });
        let dry: Vec<f32> = out.iter().map(|y| y / 1e-3).collect();
        let step = (Body::mix(1.0).dry - 1.0) / 64.0;
        assert!((dry[63] - Body::mix(1.0).dry).abs() < 1e-3, "{}", dry[63]);
        for two in dry.windows(2) {
            assert!((two[1] - two[0] - step).abs() < 1e-4, "{two:?}");
        }
    }

    #[test]
    fn body_at_zero_is_dry() {
        let h = impulse_response(0.0);
        assert_eq!(h[0], 1.0);
        assert!(h[1..].iter().all(|&x| x == 0.0));
    }
}
