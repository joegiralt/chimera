// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::BLOCK_SIZE;

use super::heads::{
    Bounds, Fade, Ghost, Head, POWER_FADE_S, Plan, Sizing, Turn, at, plan, power_of,
};
use super::read::{Pos, SourceView};
use crate::stream::stage::xfade_max;

use super::{AtWrap, LoopTime, MAX_EVENTS, Next, PingPass, TapeDeck, TapeModel, drift};

impl TapeDeck {
    /// A turn's half may have ended at `t`: at rest at the edge the head
    /// comes back (`flip_at`; true); at the end of the turn, the next edge's
    /// event is set. Out of line: `run_slow`'s loops compile leaner.
    #[inline(never)]
    pub(super) fn end_half(&mut self, t: Turn, k: &AtWrap<'_>) -> bool {
        if t.k == t.th {
            let r = self.real(self.heads[0].pos);
            self.flip_at(r, k);
            true
        } else {
            if t.k == 2 * t.th {
                self.set_turning(None);
                self.event = self.pp_event();
            }
            false
        }
    }

    /// The next pass's bounds from the eased macros, the walk, and END and
    /// XFADE now. SCRUB's loop is `[0, Ll)` behind the finger.
    pub(super) fn next_bounds(&self, k: &AtWrap<'_>) -> Bounds {
        let (ws, we) = (self.next_ws.min(k.frames - 1), self.we);
        match self.model() {
            TapeModel::Scrub => {
                let b = Bounds::of_min(
                    0,
                    we - ws,
                    Sizing {
                        size: LoopTime::of_length(self.mac.size).share_of(we - ws, k.rate),
                        place: 0.0,
                        xfade: k.xfade,
                    },
                    k.rate,
                    self.min_len,
                );
                if self.mirror() { b.mirror(self.n) } else { b }
            }
            _ => {
                let place = drift::place(self.mac.position, self.drift);
                let xfade = if self.ping() { 0.0 } else { k.xfade };
                let size = self.loop_size();
                let b = Bounds::of_min(ws, we, Sizing { size, place, xfade }, k.rate, self.min_len);
                if self.fed() {
                    // The loop head holds XFADE before the loop, at most
                    // `XFADE_MAX_MS` of source (§ 7.3 step 6, private #584).
                    b.lx_at_most(xfade_max(k.rate))
                } else {
                    b
                }
            }
        }
    }

    /// The head reached `event`: a fade starts (or is put off), a fade
    /// ends at the wrap, a pass with no fade splices, or PING-PONG turns.
    /// A loop shorter than a sample's step may need more than one.
    #[cold]
    #[inline(never)]
    pub(super) fn on_event(&mut self, k: &AtWrap<'_>) {
        for _ in 0..MAX_EVENTS {
            let h = self.heads[0].pos;
            if h.whole() < self.event {
                return;
            }
            #[cfg(any(test, feature = "test-support"))]
            {
                self.events += 1;
            }
            self.runup = false;
            if self.ping() {
                self.turn(k);
                continue;
            }
            let le = self.bounds.le();
            if let Some(f) = self.fade.take() {
                // The wrap: the second head plays on as the first, in its
                // own frame if it was a flip's.
                let flip = self.heads[1].mirror != self.mirror();
                self.heads[0] = self.heads[1];
                self.jumped = true;
                if flip {
                    self.off = if self.mirror() {
                        at(self.n - 1)
                    } else {
                        Pos(0)
                    };
                    self.ws = self.fade_ws;
                }
                self.bounds = f.next;
                self.gain = 0.0;
                self.event = self.bounds.fade_at();
            } else if h.whole() >= le {
                let nx = self.pending.take().unwrap_or(self.upcoming());
                let next = nx.b;
                let len = (next.frames() as u64) << 32;
                let over = (h - at(le)).0;
                let over = if over >= len { over % len } else { over };
                let pos = at(next.ls()) + Pos(over);
                if nx.rev != self.mirror() {
                    // A hard splice that flips: the head going out plays on
                    // the old way under the clamp's fade.
                    self.flip_fade(h, pos, nx);
                    continue;
                }
                self.heads[0].pos = pos;
                self.jumped = true;
                self.bounds = next;
                self.event = next.fade_at();
            } else {
                let nx = self.pending.unwrap_or(self.upcoming());
                let next = nx.b;
                // SCRUB's loop has nothing before it: its fades fold.
                let ws = if self.model() == TapeModel::Scrub {
                    next.ls()
                } else {
                    nx.ws.min(k.frames - 1)
                };
                let rem = at(le) - h;
                match plan(rem, &next, ws, le) {
                    Plan::Fade { restart } => {
                        self.pending = None;
                        self.heads[1] = Head {
                            pos: restart - rem,
                            mirror: nx.rev,
                        };
                        self.fade_ws = nx.ws;
                        let mut f = Fade::new(at(le), rem, next);
                        let secs = (rem.whole() as f32 + rem.frac()) / f32::from(k.rate);
                        if secs >= POWER_FADE_S {
                            f.power = self.fade_power(h, restart - rem, rem.whole(), k);
                        }
                        self.fade = Some(f);
                        self.event = le;
                    }
                    Plan::Later(frame) => {
                        self.pending = Some(nx);
                        self.event = frame;
                    }
                    Plan::Splice => {
                        self.pending = Some(nx);
                        self.event = le;
                    }
                }
            }
        }
    }

    /// A long fade's power (`heads::power_of`) from its heads at `h0` and
    /// `h1`, `span` frames: read where they will, forward in the source's
    /// frame; elsewhere (mirrored, SCRUB, or too few frames held) a sum to
    /// 1, which never peaks.
    #[cold]
    fn fade_power(&self, h0: Pos, h1: Pos, span: u32, k: &AtWrap<'_>) -> f32 {
        let plain = !self.mirror() && self.model() != TapeModel::Scrub;
        let measured = plain
            .then(|| power_of(k.v, h0.whole(), k.v1, h1.whole(), span))
            .flatten();
        measured.unwrap_or(0.0)
    }

    /// The next pass as worked out this block, in its frame.
    fn upcoming(&self) -> Next {
        Next {
            b: self.next,
            rev: self.next_rev,
            ws: self.next_ws,
        }
    }

    /// A flip where the pass splices hard (XFADE 0, or no room for its
    /// fade): the head at `h` plays on the old way while the output fades
    /// over `CLAMP_FADE_S` to a head at `pos` in the new frame, so a flip
    /// never clicks.
    #[cold]
    fn flip_fade(&mut self, h: Pos, pos: Pos, nx: Next) {
        let d = Pos::from_f32(self.clamp_len as f32 * self.v);
        let end = at((h + d).whole() + 1);
        self.heads[1] = Head {
            pos,
            mirror: nx.rev,
        };
        self.fade_ws = nx.ws;
        self.fade = Some(Fade::new(end, end - h, nx.b));
        self.gain = 0.0;
        self.event = end.whole();
    }

    /// A flip's fade: the two heads read the source each in its own frame
    /// (LOOP's: mirrored at `n − 1 − u`; the first head's `M0`, the
    /// second's the other), to the fade's end, where the wrap hands over
    /// (`on_event`). A whole block can sit in a long one, so it costs what
    /// a fade does.
    #[inline(never)]
    pub(super) fn run_flip<const M0: bool>(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        v: &SourceView<'_>,
        (mut i, mut cur, step): (usize, u64, u64),
        k: &AtWrap<'_>,
    ) -> (usize, u64) {
        let Some(f) = self.fade else { return (i, cur) };
        let last = at(self.n - 1);
        let [mut h0, mut h1] = self.heads.map(|h| h.pos);
        let (ev, mut g) = (self.event, self.gain);
        while i < BLOCK_SIZE {
            let a = v.read(if M0 { last - h0 } else { h0 });
            g = f.gain(h0);
            out[i] = a + g * (v.read(if M0 { h1 } else { last - h1 }) - a);
            cur = cur.wrapping_add(step);
            h0 = h0 + Pos(cur);
            h1 = h1 + Pos(cur);
            i += 1;
            if h0.whole() >= ev {
                break;
            }
        }
        (self.heads[0].pos, self.heads[1].pos) = (h0, h1);
        self.gain = g;
        if h0.whole() >= ev {
            self.on_event(k);
        }
        (i, cur)
    }

    /// PING-PONG reached `event`: the run-up to an edge starts, so the
    /// head slows to a stop there and comes back (`TURN_S` each way, less in
    /// a short loop). With no room for one, the head reflects at the edge,
    /// `h = 2·edge − h`, and its direction flips (`flip_at`); run past it by
    /// more than a step, the output fades to the reflected head (a fade
    /// already running is retargeted).
    fn turn(&mut self, k: &AtWrap<'_>) {
        let b = self.bounds;
        let h = self.heads[0].pos;
        if h.whole() < b.le() {
            let rem = at(b.le()) - h;
            let rem = rem.whole() as f32 + rem.frac();
            let Some(&PingPass {
                inv_v, turn_len, ..
            }) = self.pp()
            else {
                return;
            };
            let th = (2.0 * rem * inv_v).min(turn_len as f32) as u16;
            if th >= 2 {
                self.set_turning(Some(Turn {
                    k: 0,
                    th,
                    unit: (1u32 << 16) / (2 * th as u32),
                }));
                self.event = u32::MAX;
            } else {
                self.event = b.le();
            }
            return;
        }
        let len = (b.frames() as u64) << 32;
        let past = (h - at(b.le())).0;
        let over = Pos(if past >= len { past % len } else { past });
        // The reflected head, in source frames.
        let r = if self.mirror() {
            at(b.ls()) + over
        } else {
            at(b.le()) - over
        };
        // Past the edge by more than a step (the speed rose mid-turn), the
        // reflected head reads where this one never played: the output
        // fades there, as a clamp's does.
        if (past >> 32) as f32 > self.v + 1.0 {
            self.fade_from(self.real(h), self.mirror(), k);
        }
        self.flip_at(r, k);
    }

    /// The head jumps from `pos` (source frames, going `back` or up): the
    /// output fades from there over `CLAMP_FADE_S`. A fade already running
    /// is retargeted (R1): its ghost restarts at `pos`, and the output it
    /// had reached, `a + g·(head − a)` (moved to its own hold, if any), is
    /// the new fade's `hold`, so the output carries on and fades from there.
    fn fade_from(&mut self, pos: Pos, back: bool, k: &AtWrap<'_>) {
        let hold = self.ghost().map(|gh| {
            let (g, a) = (self.gain, k.v.read(gh.pos));
            let y = a + g * (k.v.read(pos) - a);
            gh.hold.map_or(y, |h| y + (1.0 - g) * (h - y))
        });
        self.set_ghost(Some(Ghost {
            pos,
            hold,
            back,
            done: 0,
            len: self.clamp_len,
        }));
        self.gain = 0.0;
    }

    /// PING-PONG's frame for a head at `r` (source frames) going down
    /// (`back`) or up in loop `b`: its `u`, signed.
    fn enter(&mut self, back: bool, r: Pos, b: &Bounds) -> i64 {
        self.set_mirror(back);
        if back {
            self.off = at(b.ls() + b.le());
            self.off.0 as i64 - r.0 as i64
        } else {
            self.off = Pos(0);
            r.0 as i64
        }
    }

    /// The source frame a head at `u` reads.
    pub(super) fn real(&self, u: Pos) -> Pos {
        if self.mirror() { self.off - u } else { u }
    }

    /// Where PING-PONG's run-up to the pass's far edge starts: half the
    /// distance a turn at this speed takes, at most a quarter of the loop.
    pub(super) fn pp_event(&self) -> u32 {
        let b = self.bounds;
        let turn_len = self.pp().map_or(0, |pp| pp.turn_len);
        let half = self.v * turn_len as f32 * 0.5;
        b.le() - (half as u32).min(b.frames() / 4)
    }

    /// The bounds a clamp's fade holds, lengthened to this block's floor
    /// within the window (F2), away from the edge the head turns at (going
    /// `back` from `le`, else from `ls`): they only grow round the head, so
    /// it stays inside and nothing moves while the fade runs.
    fn held(&self, back: bool) -> Bounds {
        let b = self.bounds;
        let ws = self.ws.min(self.n - 1);
        let len = self.min_len.min(self.we - ws);
        if b.frames() >= len {
            return b;
        }
        let ls = if back {
            b.le().saturating_sub(len).max(ws)
        } else {
            b.ls().min(self.we - len)
        };
        Bounds::plain(ls, len)
    }

    /// PING-PONG turns at `r` (source frames): the frame mirrors, so the
    /// head runs forward in `u` again. New bounds latch here (while a clamp
    /// fades, only the floor: `held`). A head outside them that would not be
    /// in within `CLAMP_FADE_S` moves to the clamped place inside under a
    /// fade that long.
    fn flip_at(&mut self, r: Pos, k: &AtWrap<'_>) {
        let back = !self.mirror();
        // Where the head is before any jump: `r` at a turn's rest, the
        // overshooting head on a late reflection (whose fade is started).
        let pre = self.real(self.heads[0].pos);
        let nb = if self.ghost().is_some() {
            self.held(back)
        } else {
            self.next
        };
        let (lo, hi) = (at(nb.ls()).0 as i64, at(nb.le()).0 as i64 - 1);
        let mut u = self.enter(back, r, &nb);
        if u > hi {
            // Past the far edge: the head comes in from the near one,
            // the other way.
            u = self.enter(!back, r, &nb);
        }
        // A head outside that would be in within a clamp's time plays on
        // from where it is (bounds moved by a frame, a turn's overshoot).
        // Further out, it moves to the clamped place under a fade; while
        // one fades the bounds hold, and the fade is retargeted from here
        // (unless a late reflection just started it here).
        let mut inside = u.clamp(lo, hi);
        // Below 0 (a loop shrunk under a head going down at POSITION 0) it
        // would wrap: clamped.
        let reach = self.pp().map_or(0.0, |pp| pp.reach);
        if u >= 0 && (((inside - u) >> 32) as f32) < reach {
            inside = u;
        } else if self.ghost().is_none_or(|g| g.done > 0 || g.pos != pre) {
            self.fade_from(pre, back, k);
        }
        self.heads[0].pos = Pos(inside as u64);
        self.bounds = nb;
        self.event = self.pp_event();
    }
}
