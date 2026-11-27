// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::dsp::filter::FilterMode;

use super::{Knobs, Machine, Swept, fm_at};
use crate::drums::parts::*;

// ---------------------------------------------------------------- plain

pub(super) struct Plain {
    body: Option<Swept>,
    pulse: Option<(Pulse, f32, f32, Decay, Flt)>,
    noise: Option<(Hiss, Flt, f32)>,
    amp: Decay,
    vel: f32,
}

impl Plain {
    pub(super) fn sine(k: Knobs, vel: f32) -> Self {
        Self {
            body: Some(Swept::new(
                expo(k[0], 30.0, 2000.0),
                48.0 * k[2],
                expo(k[3], 0.002, 0.2),
            )),
            pulse: None,
            noise: None,
            amp: Decay::t60(expo(k[1], 0.02, 3.0)),
            vel,
        }
    }

    pub(super) fn noise(k: Knobs, vel: f32, seed: u32) -> Self {
        // TONE: below ½ a low-pass closing, above a high-pass opening.
        let (mode, hz) = if k[1] < 0.5 {
            (FilterMode::Lp12, expo(k[1] * 2.0, 200.0, 20_000.0))
        } else {
            (FilterMode::Hp24, expo((k[1] - 0.5) * 2.0, 20.0, 10_000.0))
        };
        Self {
            body: None,
            pulse: None,
            noise: Some((Hiss::new(seed), Flt::clean(mode, hz, 0.0), hz)),
            amp: Decay::t60(expo(k[0], 0.01, 2.0)),
            vel,
        }
    }

    pub(super) fn impulse(k: Knobs, vel: f32) -> Self {
        Self {
            body: None,
            pulse: Some((
                Pulse::new(k[6]),
                expo(k[0], 30.0, 2000.0),
                48.0 * k[2] / 12.0,
                Decay::tau(expo(k[3], 0.002, 0.2)),
                Flt::clean(FilterMode::Hp24, 20.0, 0.0),
            )),
            noise: None,
            amp: Decay::t60(expo(k[1], 0.02, 3.0)),
            vel,
        }
    }
}

impl Machine for Plain {
    fn block(&mut self, out: &mut Blk, fm: Option<&Blk>) {
        if let Some(b) = &mut self.body {
            for (i, o) in out.iter_mut().enumerate() {
                *o = 0.9 * b.tick(fm_at(fm, i));
            }
        } else if let Some((p, f0, oct, sw, hp)) = &mut self.pulse {
            for (i, o) in out.iter_mut().enumerate() {
                *o = -1.2 * p.tick(*f0 * libm::exp2f(*oct * sw.next()) * fm_at(fm, i));
            }
            hp.run(out, 20.0);
        } else if let Some((h, f, hz)) = &mut self.noise {
            *out = h.block().map(|v| 0.4 * v);
            f.run(out, *hz);
        }
        for o in out.iter_mut() {
            *o *= self.vel * self.amp.next();
        }
    }
}
