// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

mod sweeps;
use super::super::fed::OpenCall;
use super::super::{Fed, TapShape, g_at, ramps, tap_g_range};
use super::{CLEAN_MODES, Clean, OpenTop, Ramps, clean_k, coef, trim};
use crate::hw::BLOCK_SIZE;

impl OpenTop {
    /// The door's block entry (private #695): LP4's block on the raw ramps
    /// `c.r`. A block whose `g` moves per sample (a tap, FB, or a
    /// sweep that reaches the band) lifts, damps and weighs each
    /// sample's `g` after the taps and FB (`moved`); a held or glided
    /// one its ends, the dry mixed by their weights.
    #[inline(never)]
    pub(in crate::dsp::filter) fn call(c: OpenCall<'_, '_>) {
        let OpenCall {
            clean,
            buf,
            r,
            mods,
            fs,
        } = c;
        let top = OpenTop::for_rate(fs);
        let gr = tap_g_range(fs);
        let t = TapShape::new(mods, gr, clean_k);
        let raw = r.g;
        // Fully open across the block, no route, tap or FB: its output
        // is its input, so the cascade idles at rest and starts from it
        // when a knob takes CUTOFF off the top (ADR 0374).
        if mods.glide
            && !crate::dsp::skips::forced(crate::dsp::skips::Skip::OpenTop)
            && t.is_none()
            && !mods.fb.on()
            && [raw.0, raw.1]
                .iter()
                .all(|&g| top.weight(top.lifted(g)).to_bits() == 1.0f32.to_bits())
        {
            (clean.s1, clean.s2, clean.fbp) = ([0.0; 2], [0.0; 2], 0.0);
            return;
        }
        let sweeps = raw.0 != raw.1 && raw.0.max(raw.1) > top.lo;
        if t.is_some() || mods.fb.on() || sweeps {
            clean.moved(&top, buf, r, t.as_ref(), mods.fb, gr);
            return;
        }
        let (u0, u1) = (top.u(raw.0), top.u(raw.1));
        let r = Ramps {
            g: (top.lifted(raw.0), top.lifted(raw.1)),
            k: (OpenTop::damped(r.k.0, u0), OpenTop::damped(r.k.1, u1)),
            ..r
        };
        let w = (top.weight(r.g.0), top.weight(r.g.1));
        if w == (0.0, 0.0) {
            clean.run::<2>(buf, r, None, mods.glide, Fed::OFF, fs);
        } else {
            let dry = *buf;
            clean.run::<2>(buf, r, None, mods.glide, Fed::OFF, fs);
            if w == (1.0, 1.0) {
                // Fully open under a route: the input, the cascade run
                // for its states.
                *buf = dry;
            } else {
                Clean::open(&dry, buf, w);
            }
        }
    }
}

impl Clean {
    /// LP4's moving block through its open top (private #695): each sample's
    /// `g` after the taps and FB lifted, its `k` damped and its dry
    /// weighed, so modulation and sweeps reach the top (private #1135's
    /// review, I1). Under the band it is `moving::<2>`'s, or FB's
    /// `fed`, bit for bit.
    fn moved(
        &mut self,
        top: &OpenTop,
        buf: &mut [f32; BLOCK_SIZE],
        r: Ramps,
        tap: Option<&TapShape>,
        fb: Fed,
        gr: (f32, f32),
    ) {
        let n = BLOCK_SIZE as f32;
        let (g_step, k_step) = ((r.g.1 - r.g.0) / n, (r.k.1 - r.k.0) / n);
        let (mut g, mut k) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
        ramps(&mut g, &mut k, (r.g.0, g_step), (r.k.0, k_step), false);
        if let Some(t) = tap {
            t.apply(&mut g, &mut k);
        }
        let mode = CLEAN_MODES[2];
        let tr = (trim(mode, r.k.0), trim(mode, r.k.1));
        let t_step = (tr.1 - tr.0) / n;
        let on = fb.on();
        for (i, s) in buf.iter_mut().enumerate() {
            let gi = if on {
                fb.g(g[i], i, self.fbp, gr)
            } else {
                g[i]
            };
            // A tap or FB moving `g` up keeps the band's lift (the ramp's
            // place in it), toward the dry; moving it down takes the band
            // back as CUTOFF would, so it reaches as deep as under it.
            let gb = g_at(r.g.0, g_step, i);
            let u = top.u(gb.min(gi));
            let x = *s;
            *s = if u <= 0.0 {
                self.tick::<2>(x, &coef::<2>(gi, k[i], g_at(tr.0, t_step, i)))
            } else {
                let (gl, ki) = (top.lifted_at(gi, u), OpenTop::damped(k[i], u));
                let w = top.weight(gl);
                // The trim is the ramp's, as under the band, and moves
                // only by the band's damping of the ramp's `k`: 0 at the
                // band's edge, so a tap's RES crossing it never steps
                // the gain (private #1135's re-review).
                let kr = g_at(r.k.0, k_step, i);
                let tri =
                    g_at(tr.0, t_step, i) + (trim(mode, OpenTop::damped(kr, u)) - trim(mode, kr));
                self.tick::<2>(x, &coef::<2>(gl, ki, tri)) * (1.0 - w) + x * w
            };
            if on {
                fb.feed(&mut self.fbp, *s);
            }
        }
        if !on {
            self.fbp = 0.0;
        }
    }

    /// LP4 near the top (private #695): `wet·(1 − w) + dry·w`, `w` ramped
    /// across the block as `g` is, landing on `w.1` on its last
    /// sample; at 1, the dry exactly.
    #[inline(always)]
    fn open(dry: &[f32; BLOCK_SIZE], wet: &mut [f32; BLOCK_SIZE], w: (f32, f32)) {
        let step = (w.1 - w.0) / BLOCK_SIZE as f32;
        for (i, (y, &x)) in wet.iter_mut().zip(dry).enumerate() {
            let wi = g_at(w.0, step, i);
            *y = *y * (1.0 - wi) + x * wi;
        }
    }
}
