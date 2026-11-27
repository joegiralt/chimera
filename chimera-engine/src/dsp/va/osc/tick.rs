// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::ramps::pulse_ramps;
use super::{Blk, Morph, NO_WRAP, Pulse, Ramps, SawOff, Tick, VarOsc};
use crate::dsp::va::stability::WrapJitter;
use crate::dsp::{Unit, clampf};

impl VarOsc {
    /// One sample at `inc` cycles a sample and morph `m`, exact (its own
    /// run). `sync` is a master's wrap `t` samples ago: the phase restarts
    /// at 0 there (spec § Combine).
    pub fn tick(&mut self, inc: f32, m: Morph, sync: Option<f32>) -> Tick {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.logged = 0;
        }
        let r = Ramps {
            inc: (inc, 0.0),
            wave: (m.wave.get(), 0.0),
            shape: (m.shape.get(), 0.0),
        };
        let mut out = [0.0f32];
        let mut mk = [[sync.map_or(NO_WRAP, |t| clampf(t, 0.0, 1.0)), NO_WRAP]];
        let draw = &mut || WrapJitter::NONE;
        let mut jit = WrapJitter::NONE;
        self.render::<1, true, true, true, false>(
            &mut out,
            &mut mk,
            &r,
            &mut jit,
            draw,
            &[0.0],
            (0.0, 0.0),
        );
        let [wr, fl] = mk[0];
        Tick {
            out: out[0],
            wrap: (wr >= 0.0).then_some(wr),
            flip: (fl >= 0.0).then_some(fl),
        }
    }

    /// `tick` with no sync at WAVE's pulse end (1), where `render` plays
    /// only the SAW–PULSE pair: one run linked, not three.
    #[inline(never)]
    pub fn tick_pulse(&mut self, inc: f32, shape: Unit) -> f32 {
        let r = pulse_ramps(inc, shape);
        let blk = self.block::<false, false, true>(&r, 1, WrapJitter::NONE);
        self.pulse_run(&r, &blk)
    }

    /// `tick_pulse` at `f0` × `m` Hz a sample (`inc_for`), bit for bit,
    /// its setup hoisted: SHAPE's constants are filled once, and a sample
    /// at the last one's `inc` reuses its edge rates. A sample whose width
    /// `inc` floors (`Shaped::fill`), or that follows one, takes the full
    /// setup, so it holds at any SHAPE and `inc`.
    #[inline(never)]
    pub fn tick_pulses<const N: usize>(
        &mut self,
        f0: f32,
        m: &[f32; N],
        shape: Unit,
        out: &mut [f32; N],
    ) {
        let w = 0.5 - 0.45 * shape.get();
        // the last sample's `inc` and edge rates, if both its ends were free
        let mut last: Option<(f32, Blk)> = None;
        let mut was_free = false;
        for (o, &m) in out.iter_mut().zip(m) {
            let inc = self.inc_for(f0 * m);
            let r = pulse_ramps(inc, shape);
            let free = inc <= w;
            let flat = was_free && free;
            let blk = match last {
                Some((i, b)) if i == inc => b,
                _ => {
                    // free after free: the last sample's end is both ends
                    if flat {
                        self.sh[0] = self.sh[1];
                    }
                    self.next_ok = flat;
                    self.block::<false, false, true>(&r, 1, WrapJitter::NONE)
                }
            };
            last = flat.then_some((inc, blk));
            was_free = free;
            *o = self.pulse_run(&r, &blk);
        }
    }

    /// `tick_pulse` `N` times at a steady `inc`, bit for bit, as one run:
    /// its edges re-anchored a sample (`ANCHOR`), as `tick_pulse`'s own
    /// setup does, the rest of the setup once. It holds while the pulse's
    /// width is not floored by `inc` (`Shaped::fill`), as at a square.
    #[inline(never)]
    pub fn block_pulse<const N: usize>(&mut self, inc: f32, shape: Unit, out: &mut [f32; N]) {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.logged = 0;
            self.runs = 1;
        }
        let r = pulse_ramps(inc, shape);
        let blk = self.block::<false, false, true>(&r, N, WrapJitter::NONE);
        let mut mk = [[NO_WRAP, NO_WRAP]; N];
        let mut jit = WrapJitter::NONE;
        self.run_in::<SawOff, Pulse, N, false, false, false, false, false, true>(
            &blk,
            (0, N),
            &r,
            out,
            &mut mk,
            &mut jit,
            &mut || WrapJitter::NONE,
            &[0.0; N],
            (0.0, 0.0),
        );
    }

    /// `tick_pulse`'s run, on its block's edge rates.
    #[inline(always)]
    fn pulse_run(&mut self, r: &Ramps, blk: &Blk) -> f32 {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.logged = 0;
            self.runs = 1;
        }
        let mut out = [0.0f32];
        let mut mk = [[NO_WRAP, NO_WRAP]];
        let mut jit = WrapJitter::NONE;
        self.run::<SawOff, Pulse, 1, false, false, false, false>(
            blk,
            (0, 1),
            r,
            &mut out,
            &mut mk,
            &mut jit,
            &mut || WrapJitter::NONE,
            &[0.0],
            (0.0, 0.0),
        );
        out[0]
    }

    /// `tick` on the `MOD` path: the read moves `dir·inc + rr_extra` (PM's
    /// form, `k = (0, 1)`); `turn` is a reversing sync's turn `t` samples
    /// ago (the reversing branch). `wrap` and `flip` are the clock's.
    #[cfg(any(test, feature = "test-support"))]
    pub fn tick_mod(&mut self, inc: f32, m: Morph, rr_extra: f32, turn: Option<f32>) -> Tick {
        self.logged = 0;
        let r = Ramps {
            inc: (inc, 0.0),
            wave: (m.wave.get(), 0.0),
            shape: (m.shape.get(), 0.0),
        };
        let mut out = [0.0f32];
        let mut mk = [[turn.map_or(NO_WRAP, |t| clampf(t, 0.0, 1.0)), NO_WRAP]];
        let draw = &mut || WrapJitter::NONE;
        let mut jit = WrapJitter::NONE;
        self.render::<1, true, true, true, true>(
            &mut out,
            &mut mk,
            &r,
            &mut jit,
            draw,
            &[rr_extra],
            (0.0, 1.0),
        );
        let [wr, fl] = mk[0];
        Tick {
            out: out[0],
            wrap: (wr >= 0.0).then_some(wr),
            flip: (fl >= 0.0).then_some(fl),
        }
    }
}
