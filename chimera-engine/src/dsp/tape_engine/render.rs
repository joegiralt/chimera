// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::ops::Range;

use chimera_hal::BLOCK_SIZE;

use super::heads::at;
use super::read::{Pos, SourceView};
use super::span::{Reads, Stop};
use crate::dsp::algo::math::clampf;
use crate::stream::units::{Cents, SourceRate};

use super::{
    BLOCK_RATE, END_RAMP, MACRO_SETTLE, MachineState, Macros, Once, Tape, TapeDeck,
    TapeEngineParams, TapeModel, TapeState, Wow, inc, run_out, tron, wave,
};

impl TapeDeck {
    pub fn render(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        p: &TapeEngineParams,
        v: &SourceView<'_>,
        sample_rate: u32,
    ) {
        self.render_reads(out, p, &Reads::whole(*v), sample_rate);
    }

    /// `render` through a block's reads: a row's, or a streamed note's
    /// spans (`span::Reads`), whose output takes the cursor's gain.
    pub(super) fn render_reads(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        p: &TapeEngineParams,
        reads: &Reads<'_>,
        sample_rate: u32,
    ) {
        let (v, _) = reads.run(0);
        let v = &v;
        if !self.is_active() {
            out.fill(0.0);
            self.last = 0.0;
            return;
        }
        let to = Macros::of(p);
        let first = core::mem::take(&mut self.first);
        if first {
            self.mac = to;
        } else {
            self.mac.ease(&to);
        }
        // Eased to 0, TAPE's cents shrink with it; stored at 0 and under
        // `MACRO_SETTLE` it is 0 and the transport rests. AGE likewise. Each
        // settle sits behind its stage's own test, so a stage at rest pays
        // only that test.
        self.cents = if self.mac.tape > 0.0 {
            if to.tape == 0.0 && self.mac.tape < MACRO_SETTLE {
                self.mac.tape = 0.0;
                Cents::ZERO
            } else {
                self.transport()
            }
        } else {
            Cents::ZERO
        };
        if self.mac.age > 0.0 && to.age == 0.0 && self.mac.age < MACRO_SETTLE {
            self.mac.age = 0.0;
        }
        self.slide.tick();
        if let MachineState::Wave(w) = &mut self.machine {
            let target = clampf(
                wave::cycles(
                    self.note.get(),
                    self.pitch.get() + self.cents.get(),
                    sample_rate,
                ) * self.slide.value(),
                f32::EPSILON,
                wave::CYCLES_MAX,
            );
            let m = self.mac;
            w.render(
                out,
                v,
                self.inc.step(target),
                (m.position, m.motion, m.size),
                (first, sample_rate),
            );
        } else if self.one() {
            self.render_once(out, reads, sample_rate);
        } else if self.model() == TapeModel::Stretch {
            let target = self.target_inc(v.desc().rate(), Cents::ZERO, sample_rate);
            let ramp = self.inc.step(target);
            let m = self.mac;
            if let MachineState::Stretch(st) = &mut self.machine
                && !st.render(out, v, ramp, &m, p, sample_rate)
            {
                self.end();
            }
        } else {
            self.render_heads(out, reads, (p, first), sample_rate);
            // The gain's fall a sample before the tape ran out this block.
            let mut was = None;
            if let TapeState::Rolling(left) = self.tape.state() {
                // TRON: the tape runs out, a 2 ms fall.
                let left = left.saturating_sub(BLOCK_SIZE as u32);
                self.tape = if left == 0 {
                    let k = libm::expf(-1.0 / (tron::RUN_OUT_S * sample_rate as f32));
                    was = Some(self.rel_k);
                    self.rel_k = self.rel_k.min(k);
                    Tape::OUT
                } else {
                    Tape::rolling(left)
                };
            }
            if self.rel_k != 1.0 {
                // WALK's FADE after note-off: TRON's one-pole release.
                let (mut g, k) = (self.rel, self.rel_k);
                if let Some(was) = was {
                    g = run_out::onset(out, g, (was, k));
                } else {
                    for y in out.iter_mut() {
                        *y *= g;
                        g *= k;
                    }
                }
                self.rel = g;
                if g < tron::TRON_FLOOR {
                    self.end();
                }
            }
        }

        if self.fed() {
            self.cursor.apply(out);
        }
        if core::mem::take(&mut self.ramp) {
            Self::note_on_ramp(out, self.last);
        }
        self.age.process(out, self.mac.age);
        self.last = out[BLOCK_SIZE - 1];
    }

    /// The heads' speed this block, frames a sample: the note's `inc` with
    /// PITCH, FINE, the wow and `extra` cents, a glide steal's ratio on it,
    /// clamped. Out of line: one copy for every model that plays heads.
    #[inline(never)]
    pub(super) fn target_inc(&self, rate: SourceRate, extra: Cents, sample_rate: u32) -> f32 {
        clampf(
            inc(
                rate,
                self.note,
                Cents::new(self.pitch.get() + self.cents.get() + extra.get()),
                self.root,
                sample_rate,
            )
            .get()
                * self.slide.value(),
            f32::EPSILON,
            self.inc_cap().get(),
        )
    }

    /// TAPE's transport, once a block: the head's speed deviation in cents
    /// (`Tap::speed_cents`), which `inc` ramps to across the block. TAPE 0
    /// adds exact zeros. The voice's rates were set at its seed (`tap`, depth 1), so a block
    /// only scales the offsets by TAPE.
    fn transport(&mut self) -> Cents {
        #[cfg(any(test, feature = "test-support"))]
        if self.no_transport {
            return Cents::ZERO;
        }
        Cents::new(match self.wow_kind {
            Wow::Capstan => {
                let (wow, flutter) = self.wow.offsets(&self.tap);
                (wow + flutter) * self.mac.tape
            }
            // In place of the capstan, never beside it.
            Wow::Warble => self.warble.cents(self.mac.tape, BLOCK_RATE),
        })
    }

    /// ONE's block: one head toward the window's end, its gain the
    /// release's. Within reach of the end each sample ramps to 0 over
    /// `END_RAMP` and the note ends there; a span shorter than a block's
    /// travel ends inside it.
    #[inline(never)]
    fn render_once(&mut self, out: &mut [f32; BLOCK_SIZE], reads: &Reads<'_>, sample_rate: u32) {
        // SLICE NOTE: the note picks the slice and plays at ROOT.
        let tune = self.tune();
        let target = self.target_inc(reads.run(0).0.desc().rate(), tune, sample_rate);
        let (from, to) = self.inc.step(target);
        let fast = from.max(to);
        let Some(&Once { end: once_end }) = self.once_state() else {
            return;
        };
        let rem = Pos(at(once_end).0.saturating_sub(self.heads[0].pos.0));
        let rem = rem.whole() as f32 + rem.frac();
        let reach = (BLOCK_SIZE as u32 + END_RAMP) as f32;
        let near = rem <= reach * fast + 2.0;
        // Near the end the gain ramps to 0 over `END_RAMP` samples' travel
        // at the block's fastest head: a line through its values at the
        // block's ends (the head's travel is linear, as `inc` is ramped),
        // clamped to 0..1 a sample.
        let travel = 0.5 * BLOCK_SIZE as f32 * (from + to) + 0.5 * (to - from);
        let by_end = 1.0 / (END_RAMP as f32 * fast);
        let gain = (rem * by_end, travel * by_end * (1.0 / BLOCK_SIZE as f32));
        let (from, to) = (Pos::from_f32(from).0, Pos::from_f32(to).0);
        let step = (to.wrapping_sub(from) as i64 / BLOCK_SIZE as i64) as u64;
        let mut c = (from, step, gain);
        // Run by run: each to the sample whose read leaves it.
        let (mut i, mut k) = (0, 0);
        while i < BLOCK_SIZE && self.is_active() {
            let (v, stop) = reads.run(k);
            let j = self.reach(i, (c.0, step), stop);
            c = match (self.mirror(), near) {
                (_, false) => self.once(out, &v, c, i..j),
                (false, true) => self.once_near::<false>(out, &v, c, i..j),
                (true, true) => self.once_near::<true>(out, &v, c, i..j),
            };
            (i, k) = (j, k + 1);
        }
        if self.rel < tron::TRON_FLOOR {
            self.end();
        }
    }

    /// `render_once`'s samples far from the end: the head read forward,
    /// or reversed at `off − u` (as `(u ^ m) + a`, one loop either way),
    /// under the release's gain.
    #[inline(never)]
    fn once(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        v: &SourceView<'_>,
        (mut cur, step, gain): (u64, u64, (f32, f32)),
        run: Range<usize>,
    ) -> (u64, u64, (f32, f32)) {
        let (m, a) = if self.mirror() {
            (u64::MAX, self.off.0.wrapping_add(1))
        } else {
            (0, 0)
        };
        let mut h = self.heads[0].pos;
        let (mut g, k) = (self.rel, self.rel_k);
        for y in out[run].iter_mut() {
            // Reversed at `lo` 0, the head's last fraction reads just
            // under frame 0: the position wraps, and `SourceView::read`
            // takes its whole part as `i32` −1, clamped to frame 0.
            *y = v.read(Pos((h.0 ^ m).wrapping_add(a))) * g;
            g *= k;
            cur = cur.wrapping_add(step);
            h = h + Pos(cur);
        }
        self.heads[0].pos = h;
        self.rel = g;
        (cur, step, gain)
    }

    /// The sample from `i` whose read reaches `stop`: the head stepped as
    /// `once` steps it, nothing read. A row's run never stops.
    fn reach(&self, mut i: usize, (mut cur, step): (u64, u64), stop: Stop) -> usize {
        let Stop::At(stop) = stop else {
            return BLOCK_SIZE;
        };
        let mut h = self.heads[0].pos;
        while i < BLOCK_SIZE && h.whole() < stop {
            cur = cur.wrapping_add(step);
            h = h + Pos(cur);
            i += 1;
        }
        i
    }

    /// `render_once`'s samples near the end, read forward or
    /// (`REV`) at `off − u`: the end's line falls `dr` a sample from `r`,
    /// its gain that clamped to 0..1 and smoothstepped (so the ramp has no
    /// corner where it starts), to land on 0 there, and the note ends where
    /// the head reaches END.
    #[inline(never)]
    fn once_near<const REV: bool>(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        v: &SourceView<'_>,
        (mut cur, step, (mut r, dr)): (u64, u64, (f32, f32)),
        run: Range<usize>,
    ) -> (u64, u64, (f32, f32)) {
        let off = self.off;
        let mut h = self.heads[0].pos;
        let (mut g, k) = (self.rel, self.rel_k);
        let Some(&Once { end }) = self.once_state() else {
            return (cur, step, (r, dr));
        };
        let end = at(end);
        let (mut i, stop) = (run.start, run.end.min(BLOCK_SIZE));
        while i < stop && h < end {
            r -= dr;
            let x = clampf(r, 0.0, 1.0);
            // `off − h` under frame 0 at `lo` 0: `read`'s clamp, as in `once`.
            out[i] = v.read(if REV { off - h } else { h }) * g * (x * x * (3.0 - 2.0 * x));
            g *= k;
            cur = cur.wrapping_add(step);
            h = h + Pos(cur);
            i += 1;
        }
        if h >= end {
            // The head reached END: on the block's last sample, too.
            out[i..].fill(0.0);
            self.end();
        }
        self.heads[0].pos = h;
        self.rel = g;
        (cur, step, (r, dr))
    }
}
