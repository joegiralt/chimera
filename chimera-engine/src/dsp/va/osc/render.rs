// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::ramps::{at, at_lerp, bound, end_shape, flip_place, floor, run_end, seg, val};
use super::{
    Blk, HeldPair, Kind, Lin, Pair, Pulse, RECIP, Ramps, Run, Saw, Shaped, Sine, SubEdge, Tri,
    VarOsc, WAVES, Wave, Way, am, door,
};
use crate::dsp::Unit;
use crate::dsp::va::stability::WrapJitter;

impl VarOsc {
    /// `N` samples into `out`, one sample late. Each sample's marks `mk`
    /// are its wrap `t` and its pass of the sub's flip place (`NO_WRAP` for
    /// none), side by side so a SYNC master clears both with one store:
    /// `REC` writes the wrap, `FLIP` the flip; `SYNC` restarts the phase at
    /// each wrap it reads there first. `jit` scales the increment; `draw`
    /// gives the next at each wrap (STABILITY's jitter).
    ///
    /// `MOD` reads the modulated phase (ADR 0158): sample `i`'s read rate
    /// is `ie·(dir + k.0·m[i]) + k.1·m[i]` (`ie` the jittered increment;
    /// FM `k = (1, 0)`, PM `(0, 1)`), wrapped to the nearest cycle. With
    /// `SYNC` too, a mark is a turn, not a reset: the read reverses there.
    /// A plain instance ignores `m` and `k`. The engine's `MOD` instances
    /// are `door`'s (ADR 0163); this one plays them on a host.
    #[inline(never)]
    #[expect(
        clippy::too_many_arguments,
        reason = "the block kernel's inputs, read where they live: bundling them would only be unpacked here"
    )]
    pub fn render<
        const N: usize,
        const REC: bool,
        const SYNC: bool,
        const FLIP: bool,
        const MOD: bool,
    >(
        &mut self,
        out: &mut [f32; N],
        mk: &mut [[f32; 2]; N],
        r: &Ramps,
        jit: &mut WrapJitter,
        draw: &mut impl FnMut() -> WrapJitter,
        m: &[f32; N],
        k: (f32, f32),
    ) {
        self.render_in::<N, REC, SYNC, FLIP, MOD, false>(out, mk, r, jit, draw, m, k);
    }

    /// `render`'s body, inlined into its caller: a `MOD` instance's runs
    /// are `door::run`'s, so with `bank2` they link with the door.
    #[inline(always)]
    #[expect(
        clippy::too_many_arguments,
        reason = "the block kernel's inputs, read where they live: bundling them would only be unpacked here"
    )]
    pub(super) fn render_in<
        const N: usize,
        const REC: bool,
        const SYNC: bool,
        const FLIP: bool,
        const MOD: bool,
        const PH: bool,
    >(
        &mut self,
        out: &mut [f32; N],
        mk: &mut [[f32; 2]; N],
        r: &Ramps,
        jit: &mut WrapJitter,
        draw: &mut impl FnMut() -> WrapJitter,
        m: &[f32; N],
        k: (f32, f32),
    ) {
        let blk = self.block::<SYNC, MOD, false>(r, N, *jit);
        #[cfg(any(test, feature = "test-support"))]
        {
            self.runs = 0;
        }
        // WAVE's ramp is linear: the pairs run from the first sample's to
        // the last's, one segment at a time
        let (mut pair, last, way) = (seg(r, 0), seg(r, N - 1), Way::of(r.wave.1));
        let mut i0 = 0;
        // two runs a block at most, by construction: a second run plays to
        // the block's end on its pair (`wave_reach` keeps WAVE short of a
        // second edge; rounding past it plays that pair a hair beyond its
        // end, and the next block takes the new segment). Never a third.
        let mut first = true;
        while i0 < N {
            let i1 = if pair == last || !first {
                N
            } else {
                run_end(r, pair, i0, N)
            };
            first = false;
            #[cfg(any(test, feature = "test-support"))]
            {
                self.runs += 1;
            }
            let span = (i0, i1);
            macro_rules! run {
                ($a:ty, $b:ty) => {
                    if PH && FLIP && !MOD {
                        // AM's OSC 1 (private #660): its own module's, linked high
                        am::run::<$a, $b, N, REC, SYNC, FLIP, MOD, PH>(
                            self, &blk, span, r, out, mk, jit, draw, m, k,
                        )
                    } else if MOD || PH {
                        door::run::<$a, $b, N, REC, SYNC, FLIP, MOD, PH>(
                            self, &blk, span, r, out, mk, jit, draw, m, k,
                        )
                    } else {
                        self.run::<$a, $b, N, REC, SYNC, FLIP, false>(
                            &blk, span, r, out, mk, jit, draw, m, k,
                        )
                    }
                };
            }
            match pair {
                Pair::SineTri => run!(Sine, Tri),
                Pair::TriSaw => run!(Tri, Saw),
                Pair::SawPulse => run!(Saw, Pulse),
            }
            i0 = i1;
            pair = pair.next(way);
        }
    }

    /// Every wave's SHAPE constants at the end of the block on `r` (`n`
    /// samples), kept for `render`, and the block's peak bound (`bound`:
    /// WAVE's path split at every anchor it passes).
    #[inline(never)]
    pub fn begin(&mut self, r: &Ramps, n: usize) -> f32 {
        self.ends(Shaped::all(Unit::new(val(r.shape, n)).get(), val(r.inc, n)));
        self.next_ok = true;
        bound(&self.sh[0], &self.sh[1], r.wave_at(0), r.wave_at(n))
    }

    /// The block's SHAPE ends: the last block's end (or `end`, if none is
    /// current) to `end`.
    #[inline(always)]
    fn ends(&mut self, end: Shaped) {
        self.sh[0] = if self.sh_ok { self.sh[1] } else { end };
        self.sh[1] = end;
        self.sh_ok = true;
    }

    /// The block's ends (the start is the last block's end), each edged
    /// wave's `1/r` and `|r|/6` (`r` the phase's speed past an edge at the
    /// block's middle increment; places move linearly across a block) and,
    /// for a sync slave, each wave's value and slope at phase 0 (unit weight)
    /// at the block's end. `PULSE` fills the pulse's alone (DRUM's runs,
    /// `SawOff` with `Pulse`): the other lanes are never read.
    #[inline(never)]
    pub(super) fn block<const SYNC: bool, const MOD: bool, const PULSE: bool>(
        &mut self,
        r: &Ramps,
        n: usize,
        jit: WrapJitter,
    ) -> Blk {
        // the engine's blocks have `begin`'s; a lone `tick` fills here
        if !self.next_ok {
            // `PULSE`: the pulse alone (`SawOff`, `Pulse`), only its lanes
            let e = if PULSE {
                let mut sh = Shaped::ZERO;
                sh.fill(Wave::Pulse, Unit::new(val(r.shape, n)).get(), val(r.inc, n));
                sh
            } else {
                end_shape(r, n)
            };
            self.ends(e);
        }
        self.next_ok = false;
        let [sh0, sh1] = &self.sh;
        let ie = val(r.inc, n.div_ceil(2)) * jit.factor();
        let il = RECIP[n.min(RECIP.len() - 1)];
        let mut blk = Blk {
            rate: [[(0.0, 0.0); 2]; 3],
            rinc: 1.0 / ie,
            zero: [(0.0, 0.0); 4],
            flip: match self.sub_at {
                SubEdge::Saw => 0.5 * (flip_place(sh0) + flip_place(sh1)),
                SubEdge::Wrap => 1.0,
            },
        };
        // a `MOD` read's rates are its samples' own (`cross`)
        if !MOD {
            for (e, w) in [Wave::Tri, Wave::Saw, Wave::Pulse].into_iter().enumerate() {
                if PULSE && w != Wave::Pulse {
                    continue;
                }
                let (p0, p1) = (w.pos(sh0), w.pos(sh1));
                for q in 0..2 {
                    let rate = ie - (p1[q] - p0[q]) * il;
                    blk.rate[e][q] = (1.0 / rate, rate.abs() * (1.0 / 6.0));
                }
            }
        }
        // a reset's target; a turn (`MOD`) has none
        if SYNC && !MOD {
            for (k, w) in WAVES.into_iter().enumerate() {
                blk.zero[k] = w.value_slope(w.consts(sh1, 1.0), 0.0, w.pos(sh1));
            }
        }
        blk
    }

    /// The run of samples `i0..i1` on the pair `A`, `B`: its constants lerp
    /// from the held ones (or, on a new pair, from the sample before) to
    /// those at its last sample, from the block's SHAPE ends (no fill, no
    /// divide); each edge's place glides to its place there. Inlined into
    /// the run's loop, so the `Run` stays in registers.
    #[inline(always)]
    pub(super) fn setup<A: Kind, B: Kind, const SYNC: bool, const MOD: bool>(
        &mut self,
        blk: &Blk,
        (i0, i1): (usize, usize),
        r: &Ramps,
        n: usize,
    ) -> Run {
        let mut run = Run::ZERO;
        let il = RECIP[(i1 - i0).min(RECIP.len() - 1)];
        let (a, b) = (A::WAVE, B::WAVE);
        let pair = Pair::led_by(a);
        let weight = |j: usize| pair.weight(r.wave_at(j));
        // the block's end is its SHAPE end itself; a run ending earlier
        // (a WAVE segment crossing) lerps the two ends
        let ends = (&self.sh[0], &self.sh[1]);
        let wave1 = r.wave_at(i1);
        let w1 = pair.weight(wave1);
        let (c1, p1) = if i1 == n {
            at(a, b, ends.1, w1)
        } else {
            at_lerp::<A, B>(ends, i1 as f32 * RECIP[n.min(RECIP.len() - 1)], w1)
        };
        // held: lerp on; a new note: start on the values (as its ramps do);
        // a new segment: the pair's lines from the sample before
        let (c0, p0) = match self.held_pair {
            Some(q) if q.pair == pair => (self.c, self.pos),
            None => (c1, p1),
            Some(_) => at_lerp::<A, B>(ends, i0 as f32 * RECIP[n.min(RECIP.len() - 1)], weight(i0)),
        };
        let held = HeldPair { pair, wave: wave1 };
        (self.held_pair, self.c, self.pos) = (Some(held), c1, p1);
        (run.rinc, run.inc, run.dinc) = (blk.rinc, val(r.inc, i0), r.inc.1);
        for (k, l) in run.c.iter_mut().enumerate() {
            *l = Lin {
                v: c0[k],
                d: (c1[k] - c0[k]) * il,
            };
        }
        if A::BIAS && B::BIAS {
            // one constant term, the sum (`run`'s B leaves its own out)
            let (v, e) = (c0[0] + c0[3], c1[0] + c1[3]);
            run.c[0] = Lin { v, d: (e - v) * il };
        }
        if SYNC && !MOD {
            let f = w1.get();
            let (za, zb) = (blk.zero[a.index()], blk.zero[b.index()]);
            run.y0 = (1.0 - f) * za.0 + f * zb.0;
            run.d0 = (1.0 - f) * za.1 + f * zb.1;
        }
        let mut live = 0;
        if let Some((e, u, od)) = self.glide::<MOD>(a, [p0[0], p0[1]], [p1[0], p1[1]], il) {
            live |= 1 << e;
            ([run.u[0], run.u[1]], [run.od[0], run.od[1]]) = (u, od);
            let [x, y] = blk.rate[e];
            ([run.rcp[0], run.rcp[1]], [run.ar[0], run.ar[1]]) = ([x.0, y.0], [x.1, y.1]);
        }
        if let Some((e, u, od)) = self.glide::<MOD>(b, [p0[2], p0[3]], [p1[2], p1[3]], il) {
            live |= 1 << e;
            ([run.u[2], run.u[3]], [run.od[2], run.od[3]]) = (u, od);
            let [x, y] = blk.rate[e];
            ([run.rcp[2], run.rcp[3]], [run.ar[2], run.ar[3]]) = ([x.0, y.0], [x.1, y.1]);
        }
        self.live = live;
        run
    }

    /// Wave `w`'s two edges over a run from places `p0` to `p1`: its slot,
    /// the phase since each edge and each place's step a sample, gliding
    /// to its place at the run's end. A wave entering starts on its
    /// places, uncrossed. The edges are the read's (`MOD`), else the clock's.
    #[inline(always)]
    fn glide<const MOD: bool>(
        &mut self,
        w: Wave,
        p0: [f32; 2],
        p1: [f32; 2],
        il: f32,
    ) -> Option<(usize, [f32; 2], [f32; 2])> {
        let e = w.edge_slot()?;
        // slots are 0..=2: the bound lets the indexing go unchecked
        let e = e.min(2);
        if self.live & (1 << e) == 0 {
            self.since[e] = self.enter::<MOD>(w, p0);
        }
        let (u, p) = (self.since[e], if MOD { self.read } else { self.phase });
        let step = |u: f32, end: f32| {
            // the edge's place now (a whole number of cycles off); places
            // span under ½ a cycle, so the nearest whole is its own
            let o = p - u;
            (end + floor(o - end + 0.5) - o) * il
        };
        Some((e, u, [step(u[0], p1[0]), step(u[1], p1[1])]))
    }

    /// The phase since each edge for a wave entering at places `pos`: no
    /// crossing.
    #[inline(never)]
    fn enter<const MOD: bool>(&mut self, w: Wave, pos: [f32; 2]) -> [f32; 2] {
        // places are in 0..=1 and the phase in 0..1: the edge is at the
        // place or a cycle before it
        let p = if MOD { self.read } else { self.phase };
        let u = pos.map(|x| {
            let mut o = if p < x { x - 1.0 } else { x };
            if p - o >= 1.0 {
                o += 1.0;
            }
            p - o
        });
        if w == Wave::Pulse {
            // high where the phase since the rise is the shorter (`high`)
            self.h = if u[0] < u[1] { 1.0 } else { 0.0 };
        }
        u
    }
}
