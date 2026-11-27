// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::dsp::fast_sin_turns;
use chimera_core::dsp::filter::FilterMode;

use super::{Knobs, Machine, NoiseLayer};
use crate::drums::parts::*;

// ---------------------------------------------------------------- fm

/// ALGO's operators: op 1 → op 0 (KICK, SNARE) or 2 → 1 → 0 with 2's
/// feedback (HAT). DRUM's own loop (`FmOps`) moves the pitch a sample;
/// `held` plays ALGO's kernel, its pitch a block's (the first prototypes).
pub(super) struct Fm {
    ops: FmOps,
    kernel: Option<Ops>,
    f0: f32,
    oct: f32,
    sw: f32,
    sw_k: f32,
    amp: f32,
    amp_k: f32,
    idx: f32,
    md: f32,
    md_k: f32,
    ratio: [f32; 3],
    fb: f32,
    trem: (f32, f32),
    noise: Option<NoiseLayer>,
    hp: Option<(Flt, f32)>,
    t: f32,
    vel: f32,
}

const RATIOS: [f32; 8] = [0.5, 1.0, 1.41, 2.0, 2.5, 3.0, 4.0, 7.0];

fn ratio(k: f32) -> f32 {
    RATIOS[((k * 7.99) as usize).min(7)]
}

impl Fm {
    fn base(f0: f32, t60: f32, idx: f32, md_t60: f32, ratio: [f32; 3]) -> Self {
        let bk = B as f32;
        Self {
            ops: FmOps::new(ratio[2] > 0.0),
            kernel: None,
            f0,
            oct: 0.0,
            sw: 1.0,
            sw_k: 1.0,
            amp: 1.0,
            amp_k: per_sample(t60).powf(bk),
            idx,
            md: 1.0,
            md_k: per_sample(md_t60).powf(bk),
            ratio,
            fb: 0.0,
            trem: (0.0, 0.0),
            noise: None,
            hp: None,
            t: 0.0,
            vel: 1.0,
        }
    }

    /// ALGO's kernel instead: the pitch held a block.
    pub(super) fn held(mut self) -> Self {
        let mods = if self.ratio[2] > 0.0 {
            [0, 1 << 0, 1 << 1, 0, 0, 0]
        } else {
            [0, 1 << 0, 0, 0, 0, 0]
        };
        self.kernel = Some(Ops::new(mods, 1));
        self
    }

    pub(super) fn kick(k: Knobs, vel: f32, _seed: u32) -> Self {
        let mut m = Self::base(
            expo(k[0], 30.0, 120.0),
            expo(k[1], 0.1, 3.0),
            0.5 * k[3] * k[3],
            expo(k[5], 0.01, 1.0),
            [1.0, ratio(k[4]), 0.0],
        );
        m.oct = 48.0 * k[2] / 12.0;
        // SWEEP TIME (MORE): 5 to 150 ms to 1/e, 19 ms at 50.
        m.sw_k = (-(B as f32) / (expo(k[6], 0.005, 0.15) * FS)).exp();
        // FEEDBACK (MORE): the modulator's own, as EFM-BD's MFB.
        m.fb = 0.6 * k[7];
        m.vel = vel;
        m
    }

    pub(super) fn snare(k: Knobs, vel: f32, seed: u32) -> Self {
        let mut m = Self::base(
            expo(k[0], 120.0, 400.0),
            expo(k[1], 0.05, 0.8),
            0.4 * k[4] * k[4],
            expo(k[6], 0.01, 1.0),
            [1.0, ratio(k[5]), 0.0],
        );
        let hp = expo(k[7], 300.0, 5000.0);
        m.noise = Some(NoiseLayer::new(
            seed,
            expo(k[3], 0.03, 0.6),
            FilterMode::Hp24,
            hp,
            0.0,
            0.25 * k[2],
        ));
        m.vel = vel;
        m
    }

    pub(super) fn hat(k: Knobs, vel: f32, _seed: u32) -> Self {
        let f0 = expo(k[0], 300.0, 3000.0);
        let r = expo(k[6], 0.5, 2.0);
        let mut m = Self::base(
            f0,
            expo(k[1], 0.02, 1.2),
            0.6 * k[4],
            expo(k[7], 0.02, 1.2),
            [1.0, 3.47 * r, 5.19 * r],
        );
        m.fb = k[5];
        m.trem = (k[2], expo(k[3], 2.0, 60.0));
        m.hp = Some((Flt::clean(FilterMode::Hp24, 5000.0, 0.0), 5000.0));
        m.vel = vel;
        m
    }
}

impl Machine for Fm {
    fn block(&mut self, out: &mut Blk, fm: Option<&Blk>) {
        self.sw *= self.sw_k;
        let f = self.f0 * (self.oct * self.sw).exp2();
        self.amp *= self.amp_k;
        self.md *= self.md_k;
        self.t += B as f32 / FS;
        let trem = 1.0 - self.trem.0 * 0.5 * (1.0 + fast_sin_turns(self.trem.1 * self.t));
        let g = self.amp * trem * 0.8;
        let mi = self.idx * self.md;
        let three = self.ratio[2] > 0.0;
        if let Some(k) = &mut self.kernel {
            // The kernel's `inc` is a block's: the clip's mean over it.
            let m = fm.map_or(1.0, |b| {
                (1.0 + 4.0 * b.iter().sum::<f32>() / B as f32).max(0.0)
            });
            let hz = [
                f * m * self.ratio[0],
                f * m * self.ratio[1],
                f * m * self.ratio[2],
                0.0,
                0.0,
                0.0,
            ];
            let gains = if three {
                [g, mi, mi * 0.7, 0.0, 0.0, 0.0]
            } else {
                [g, mi, 0.0, 0.0, 0.0, 0.0]
            };
            k.block(out, hz, gains, [0.0, 0.0, self.fb, 0.0, 0.0, 0.0]);
        } else {
            let gains = [g, mi, if three { mi * 0.7 } else { 0.0 }];
            self.ops
                .block(out, self.ratio.map(|r| f * r), gains, self.fb, fm);
        }
        if let Some((f, hz)) = &mut self.hp {
            f.run(out, *hz);
        }
        if let Some(n) = &mut self.noise {
            let b = n.block();
            for (o, v) in out.iter_mut().zip(&b) {
                *o += v;
            }
        }
        for o in out.iter_mut() {
            *o *= self.vel;
        }
    }
}
