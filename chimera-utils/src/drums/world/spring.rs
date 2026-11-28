// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Ring, hz};
use crate::drums::machines::{Knobs, Machine};
use crate::drums::parts::*;
use chimera_core::dsp::fast_sin_turns;
use chimera_core::dsp::filter::FilterMode;
use chimera_core::dsp::modal::Allpass1;

// --------------------------------------------------------------- SPRING

const STAGES: usize = 32;
const LINE: usize = 4096;

/// One spring: a feedback delay loop through a cascade of MODAL's
/// first-order allpasses (`Allpass1`, η < 0: lows delayed most, so each
/// pass is a falling chirp), damped by a one-pole low-pass.
pub(super) struct Coil {
    line: Vec<f32>,
    w: usize,
    len: usize,
    ap: [Allpass1; STAGES],
    lp: f32,
    a: f32,
    pub(super) g: f32,
}

impl Coil {
    pub(super) fn new(f: f32, eta: f32, t60: f32, damp_hz: f32) -> Self {
        let len = ((FS / f) as usize).clamp(2, LINE - 1);
        let mut ap = [Allpass1::default(); STAGES];
        for s in &mut ap {
            s.set(eta);
        }
        let dc = STAGES as f32 * (1.0 - eta) / (1.0 + eta);
        let lp_len = len as f32 + dc;
        Self {
            line: vec![0.0; LINE],
            w: 0,
            len,
            ap,
            lp: 0.0,
            a: 1.0 - (-core::f32::consts::TAU * damp_hz / FS).exp(),
            g: 10f32.powf(-3.0 * lp_len / (t60 * FS)),
        }
    }

    #[inline]
    pub(super) fn tick(&mut self, x: f32) -> f32 {
        let back = self.line[(self.w + LINE - self.len) & (LINE - 1)];
        let mut v = x + self.g * back;
        for s in &mut self.ap {
            v = s.process(v);
        }
        self.lp += self.a * (v - self.lp);
        self.line[self.w] = self.lp;
        self.w = (self.w + 1) & (LINE - 1);
        v
    }
}

/// BODY SPRING: PITCH · DECAY · CHIRP · SHAKE · TUBE · DAMP | TONE ·
/// SPRINGS. A struck or shaken spring (Välimäki, Parker & Abel's
/// structure), into the thunder tube's head (four membrane modes) by
/// TUBE, a second spring by SPRINGS.
pub(super) struct Spring {
    coils: Vec<(Coil, f32)>,
    n: u32,
    /// The excitation: samples, a strike's pulse or a shake's noise.
    shake: u32,
    jolts: [(u32, f32); 6],
    rng: Lcg,
    tube: Option<(Ring<4>, f32)>,
    tone: Flt,
    tone_hz: f32,
    vel: f32,
    gain: f32,
}

pub(super) fn spring(k: Knobs, vel: f32, seed: u32) -> Spring {
    let f = hz(k[0]);
    // CHIRP: each stage's DC delay from 1.5 to ~66 samples (the chirp's
    // spread over 32 stages, ~1 to ~44 ms).
    let eta = expo(1.0 - k[2], 0.03, 0.4) - 1.0;
    let t60 = expo(k[1], 0.2, 6.0);
    let damp = expo(1.0 - k[5], 900.0, 14_000.0);
    let mut coils = vec![(Coil::new(f, eta, t60, damp), 1.0)];
    if k[7] > 0.0 {
        coils.push((Coil::new(f * 0.73, eta * 0.97, t60 * 1.2, damp), k[7]));
    }
    let mut rng = Lcg(seed ^ 0x5915);
    let shake = (expo(k[3], 0.0003, 0.8) * FS) as u32;
    let jolts = core::array::from_fn(|i| {
        let at = if i == 0 {
            0
        } else {
            (rng.unit() * shake as f32) as u32
        };
        (
            at,
            if i == 0 {
                1.0
            } else {
                lin(rng.unit(), 0.3, 1.0)
            },
        )
    });
    let tube = (k[4] > 0.0).then(|| {
        let mut r = Ring::<4>::new();
        r.ratio = [1.0, 1.594, 2.136, 2.296];
        r.amp = [1.0, 0.6, 0.4, 0.3];
        r.t60 = [0.35, 0.25, 0.2, 0.18];
        r.aim((2.5 * f).clamp(50.0, 400.0));
        (r, k[4])
    });
    Spring {
        coils,
        n: 0,
        shake,
        jolts,
        rng,
        tube,
        tone: Flt::clean(FilterMode::Lp12, 8000.0, 0.0),
        tone_hz: expo(k[6], 300.0, 14_000.0),
        vel,
        gain: 0.8,
    }
}

impl Spring {
    /// The excitation at sample `n`: a 0.3 ms strike at SHAKE 0, a run of
    /// noise jolts as it rises.
    fn excite(&mut self, n: u32) -> f32 {
        if n >= self.shake.max(16) {
            return 0.0;
        }
        if self.shake < 16 {
            return if n < 8 {
                fast_sin_turns(0.5 * (n as f32 + 0.5) / 8.0) * 5.0
            } else {
                0.0
            };
        }
        let mut e = 0.0;
        for &(at, g) in &self.jolts {
            if n >= at {
                e += g * (-((n - at) as f32) / (0.02 * FS)).exp();
            }
        }
        let win = fast_sin_turns(0.5 * n as f32 / self.shake as f32);
        0.06 * self.rng.next() * e * win
    }
}

impl Machine for Spring {
    fn block(&mut self, out: &mut Blk, _fm: Option<&Blk>) {
        for o in out.iter_mut() {
            let x = self.excite(self.n);
            self.n += 1;
            let mut y = 0.0;
            for (c, g) in &mut self.coils {
                y += *g * c.tick(x);
            }
            if let Some((r, mix)) = &mut self.tube {
                let (a, b) = r.tick(y);
                y = (1.0 - *mix) * y + *mix * 6.0 * (a + b);
            }
            *o = y;
        }
        self.tone.run(out, self.tone_hz);
        for o in out.iter_mut() {
            *o = self.gain * (self.vel * *o).tanh();
        }
    }
}
