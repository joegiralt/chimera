// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::BLOCK_SIZE;

use super::heads::{Fade, Head, at, shortest, window_end_min, window_start};
use super::read::Pos;
use super::span::{Reads, Stop};
use crate::dsp::algo::math::clampf;

use super::{AtWrap, FingerStep, INC_MAX, STILL, Scrub, TapeDeck, TapeEngineParams, TapeModel};

impl TapeDeck {
    /// The block of a model that plays heads through a window: all but
    /// TRANSWAVE.
    pub(super) fn render_heads(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        reads: &Reads<'_>,
        (p, first): (&TapeEngineParams, bool),
        sample_rate: u32,
    ) {
        let (v, _) = reads.run(0);
        let v = &v;
        let rate = v.desc().rate();
        // KEY POSITION plays SCRUB at ROOT.
        let target = self.target_inc(rate, self.tune(), sample_rate);
        let (mut from, mut to) = self.inc.step(target);
        // The next pass's frame: LOOP's END moved across START flips it,
        // at the next wrap. Its window's start is that frame's.
        let rev = if self.lp() {
            self.reversed(self.played(p).1)
        } else {
            self.mirror()
        };
        self.next_rev = rev;
        self.next_ws = if rev == self.mirror() {
            self.ws
        } else {
            let start = if rev { 1.0 - self.start } else { self.start };
            window_start(start, v.file_frames())
        };
        let clamp_len = self.clamp_len;
        if let Some(pp) = self.pp_mut() {
            pp.inv_v = 1.0 / to;
            pp.reach = to * clamp_len as f32 + 1.0;
            self.v = to;
            if self.turning().is_none() {
                self.event = self.pp_event();
            }
        }
        let (_, end) = self.window(p, rev);
        // A flip at XFADE 0 fades over the clamp's time at this speed.
        self.v = to;
        let v1 = reads.second_at(0).0;
        let k = AtWrap {
            end,
            xfade: p.xfade,
            frames: v.frames(),
            rate,
            v,
            v1: &v1,
        };
        let scrub = self.model() == TapeModel::Scrub;
        if scrub {
            (from, to) = self.scrub_block(p, to, first, &k);
        } else {
            self.floor(from.max(to), &k);
        }
        // Every event this block latches these: worked out once.
        self.next = self.next_bounds(&k);
        if scrub {
            // A turn mirrored the frame: the next pass is in the new one.
            // A flip is LOOP's; latched before the turn, the turn's block
            // wrapped as one and dropped the finger (private #383).
            self.next_rev = self.mirror();
        }
        if self.runup && self.next_rev == self.mirror() {
            self.follow_next();
        }
        if let Some(sc) = self.scrub_mut() {
            // The finger's speed at the block's ends, frames a sample.
            let end = sc
                .df
                .0
                .wrapping_add(sc.ddf.0.wrapping_mul(BLOCK_SIZE as i64));
            let finger = sc.df.0.unsigned_abs().max(end.unsigned_abs()) as f32
                * (1.0 / crate::dsp::TWO_POW_32);
            let speed = from.max(to).max(finger);
            // Hysteresis: stop under STILL, start over twice it.
            sc.stopped = if sc.stopped && !first {
                speed <= 2.0 * STILL
            } else {
                speed < STILL
            };
        }
        let (from, to) = (Pos::from_f32(from).0, Pos::from_f32(to).0);
        let step = (to.wrapping_sub(from) as i64 / BLOCK_SIZE as i64) as u64;

        // Run by run: the first head reads each to its stop, and after a
        // wrap the loop-start head, which the second always reads.
        let (mut i, mut cur, mut run) = (0, from, 0);
        self.jumped = false;
        while i < BLOCK_SIZE {
            // The second head's view where it reads now (a prefetched
            // wrap's two slots hand over), and after a wrap the first's.
            let (second, stop1) = reads.second_at(self.heads[1].pos.whole());
            let (r, stop) = if self.jumped {
                reads.second_at(self.heads[0].pos.whole())
            } else {
                reads.run(run)
            };
            let (r, c) = (&r, (i, cur, step));
            let rs = (r, &second, stop, stop1, reads.whole);
            (i, cur) = match (self.ghost().is_some(), self.turning().is_some()) {
                (true, _) => self.run_slow::<true>(out, r, c, &k),
                (false, true) => self.run_slow::<false>(out, r, c, &k),
                (false, false) if self.flipping() => match self.mirror() {
                    false => self.run_flip::<false>(out, r, c, &k),
                    true => self.run_flip::<true>(out, r, c, &k),
                },
                (false, false) => match (self.mirror(), scrub) {
                    (false, false) => self.run::<false, false>(out, rs, c, &k),
                    (true, false) => self.run::<true, false>(out, rs, c, &k),
                    (false, true) => self.run::<false, true>(out, rs, c, &k),
                    (true, true) => self.run::<true, true>(out, rs, c, &k),
                },
            };
            if !self.jumped
                && let Stop::At(s) = stop
                && self.heads[0].pos.whole() >= s
            {
                run += 1;
            }
        }
        if scrub {
            self.hush_block(out, first);
        }
    }

    /// SCRUB's block (spec § 2 SCRUB): the loop's speed is MOTION's
    /// vari-speed, −2 to +2 times the note's; turning round, it ramps to 0
    /// first and the frame mirrors the block after. The finger follows
    /// POSITION through DRAG's one-pole, its speed bounded so the head's
    /// never passes `INC_MAX`. Returns the loop's `(from, to)` speed.
    fn scrub_block(
        &mut self,
        p: &TapeEngineParams,
        inc: f32,
        first: bool,
        k: &AtWrap<'_>,
    ) -> (f32, f32) {
        let Some(&Scrub {
            speed,
            pull,
            df,
            lead,
            aim,
            aim_pull,
            ..
        }) = self.scrub()
        else {
            return (0.0, 0.0);
        };
        let want = 2.0 * self.mac.motion * inc;
        if speed == 0.0 && want != 0.0 && (want < 0.0) != self.mirror() {
            self.turn_scrub();
        }
        let ahead = if self.mirror() { -want } else { want };
        let to = if ahead < 0.0 { 0.0 } else { ahead.min(INC_MAX) };
        let from = if first { to } else { libm::fabsf(speed) };
        let speed = if self.mirror() { -to } else { to };
        self.floor(from.max(to), k);

        let we = self.we;
        let at_n = if self.mirror() { at(self.n) } else { Pos(0) };
        let finger = self.off - at_n;
        let target = self.finger_target(self.finger_place(p.position), we);
        // The finger's speed ramps from the last block's to this one's, so
        // the head's speed is linear across the block, and bounded at
        // both ends, so everywhere in it.
        // The finger follows the aim, which follows POSITION: three poles,
        // so a step in POSITION starts the reel moving smoothly, never at
        // once.
        let toward = |from: Pos, to: Pos| {
            let left = (to.0 as i64).wrapping_sub(from.0 as i64) as f32;
            Pos((from.0 as i64).wrapping_add((aim_pull * left) as i64) as u64)
        };
        let (lead, aim, (df, df_to)) = if first {
            self.off = target + at_n;
            (target, target, (FingerStep(0), 0))
        } else {
            let lead = toward(lead, target);
            let aim = toward(aim, lead);
            let gap = (aim.0 as i64).wrapping_sub(finger.0 as i64) as f32;
            let most = (INC_MAX - from.max(to)) * crate::dsp::TWO_POW_32;
            (
                lead,
                aim,
                (
                    df,
                    clampf(pull * gap / BLOCK_SIZE as f32, -most, most) as i64,
                ),
            )
        };
        if let Some(sc) = self.scrub_mut() {
            sc.lead = lead;
            sc.aim = aim;
            sc.speed = speed;
            sc.df = df;
            sc.ddf = FingerStep(df_to.wrapping_sub(df.0) / BLOCK_SIZE as i64);
        }
        (from, to)
    }

    /// The block's floor at its fastest head, `fast` frames a sample, and
    /// the window's end it keeps. It moves only with `inc`, and the bounds it
    /// sets latch at a wrap or a turn, under the crossfades every other
    /// change goes through (or while the head runs up, with nothing in play).
    fn floor(&mut self, fast: f32, k: &AtWrap<'_>) {
        self.min_len = shortest(k.rate, fast);
        self.we = window_end_min(
            self.next_ws.min(k.frames - 1),
            k.end,
            k.frames,
            self.min_len,
        );
    }

    /// The head has yet to reach its first event, so the first pass takes
    /// this block's bounds and floor (F1): bounds latched at note-on keep
    /// that moment's floor, a fade too short for the speed the head
    /// arrives at. Not if the event would fall behind the head.
    fn follow_next(&mut self) {
        let (b, ev) = (self.bounds, self.event);
        self.bounds = self.next;
        self.event = if self.ping() {
            self.pp_event()
        } else {
            self.next.fade_at()
        };
        if self.heads[0].pos.whole() >= self.event {
            (self.bounds, self.event) = (b, ev);
        }
    }

    /// SCRUB's stopped tape is silent. A note-on into a stopped tape is
    /// silent from its first sample; a mid-note stop or start eases the
    /// output over `HUSH_S`, a smoothstep, ramped linearly across each block.
    /// The heads play on underneath, so nothing jumps when it comes back.
    fn hush_block(&mut self, out: &mut [f32; BLOCK_SIZE], first: bool) {
        let Some(sc) = self.scrub_mut() else {
            return;
        };
        let to = if sc.stopped { 0.0 } else { 1.0 };
        if first {
            sc.hush = to;
        }
        let x0 = sc.hush;
        let x1 = if sc.stopped {
            (x0 - sc.hush_step).max(0.0)
        } else {
            (x0 + sc.hush_step).min(1.0)
        };
        sc.hush = x1;
        let (g0, g1) = (x0 * x0 * (3.0 - 2.0 * x0), x1 * x1 * (3.0 - 2.0 * x1));
        if g0 == 1.0 && g1 == 1.0 {
            return;
        }
        if g0 == 0.0 && g1 == 0.0 {
            out.fill(0.0);
            return;
        }
        let dg = (g1 - g0) * (1.0 / BLOCK_SIZE as f32);
        let mut g = g0;
        for y in out.iter_mut() {
            g += dg;
            *y *= g;
        }
    }

    /// SCRUB's loop turns round: the frame mirrors about the source's
    /// length. A fade in progress runs back the way it came, so the head it
    /// faded from takes over where the fade began.
    #[cold]
    fn turn_scrub(&mut self) {
        let n = at(self.n);
        let [h0, h1] = self.heads.map(|h| h.pos);
        self.off = if self.mirror() {
            self.off - n
        } else {
            self.off + n
        };
        self.set_mirror(!self.mirror());
        self.pending = None;
        // The second head's share now, and what's left of the fade. At a
        // share of 0 the output is all `h0`'s: nothing to run back, so it
        // turns as with no fade.
        let fade = self.fade.take().and_then(|f| {
            let left = f.end - h0;
            let left = left.whole() as f32 + left.frac();
            let g = clampf(1.0 - left * f.inv, 0.0, 1.0);
            (g > 0.0).then_some((f, left, g))
        });
        match fade {
            None => {
                self.heads[0].pos = n - h0;
                self.bounds = self.bounds.mirror(self.n);
                self.event = self.bounds.fade_at();
            }
            Some((f, left, g)) => {
                // The fade runs back to where it began: the head it faded
                // from (`h0`) takes over there. Its end is rounded up to a
                // whole frame, as a wrap's is, and its slope set so the
                // gain carries on from this sample's. A fade with no slope
                // has no way back to run: it ends at the next whole frame.
                let back = if f.inv > 0.0 {
                    Pos::from_f32((1.0 / f.inv - left).max(0.0))
                } else {
                    Pos(0)
                };
                let h = n - h1;
                let whole = (1u64 << 32) - 1;
                let mut end = Pos((h + back).0.wrapping_add(whole) & !whole);
                if end.whole() <= h.whole() {
                    end = at(h.whole() + 1);
                }
                let span = end - h;
                let m = self.mirror();
                self.heads = [
                    Head { pos: h, mirror: m },
                    Head {
                        pos: n - h0,
                        mirror: m,
                    },
                ];
                self.fade = Some(Fade {
                    power: f.power,
                    ..Fade::back(end, span, g, self.bounds.mirror(self.n))
                });
                self.bounds = f.next.mirror(self.n);
                self.gain = 1.0 - g;
                self.event = end.whole();
            }
        }
    }
}
