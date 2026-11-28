// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::BLOCK_SIZE;

use super::heads::{Ghost, Turn, xmix};
use super::read::{Pos, SourceView};
use super::span::Stop;

use super::{AtWrap, TapeDeck, hold};

impl TapeDeck {
    /// Samples of one head, or of a fade's two, each run up to the next
    /// event, in a frame fixed at compile time: `MIRROR` reads at
    /// `off − u`, `MOVING` (SCRUB) moves `off` by `df` a sample, `df`
    /// ramped by `ddf`. LOOP reversed and PING-PONG down track the read
    /// position `r = off − u` itself, with the event and the fade's end
    /// moved into it. The heads live in locals; the state is written back
    /// only around an event and at the end. Returns where it stopped: the
    /// block's end, or an event that changed the frame or started a
    /// slow run.
    #[inline(never)]
    pub(super) fn run<const MIRROR: bool, const MOVING: bool>(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        (v, v1, stop, stop1, whole): (&SourceView<'_>, &SourceView<'_>, Stop, Stop, bool),
        (mut i, mut cur, step): (usize, u64, u64),
        k: &AtWrap<'_>,
    ) -> (usize, u64) {
        let [mut h0, mut h1] = self.heads.map(|h| h.pos);
        // The second head hands to its next view before this read.
        let s1 = match stop1 {
            Stop::At(s) => s,
            Stop::Never => u32::MAX,
        };
        // A run's stop is one more event: it hands the head to the next.
        let at = |ev: u32| match stop {
            Stop::At(s) => ev.min(s),
            Stop::Never => ev,
        };
        let (mut df, ddf) = self.finger();
        let (mut ev, mut g, mut off) = (at(self.event), self.gain, self.off);
        while i < BLOCK_SIZE {
            let mut hit = false;
            if MIRROR && !MOVING {
                // In `r`: `h0 ≥ ev` is `r0 ≤ off − ev`, signed.
                let mut r0 = off - h0;
                let rev = (off.0 as i64).wrapping_sub((ev as i64) << 32);
                match self.fade {
                    None => {
                        while i < BLOCK_SIZE {
                            out[i] = v.read(r0);
                            cur = cur.wrapping_add(step);
                            r0 = r0 - Pos(cur);
                            i += 1;
                            if r0.0 as i64 <= rev {
                                hit = true;
                                break;
                            }
                        }
                    }
                    Some(f) => {
                        // The second head reads `e` behind the first.
                        let rend = off - f.end;
                        let e = h1 - h0;
                        while i < BLOCK_SIZE {
                            let a = v.read(r0);
                            let rem = r0 - rend;
                            g = 1.0 - (rem.whole() as f32 + rem.frac()) * f.inv;
                            out[i] = xmix(a, v.read(r0 - e), g, f.power);
                            cur = cur.wrapping_add(step);
                            r0 = r0 - Pos(cur);
                            i += 1;
                            if r0.0 as i64 <= rev {
                                hit = true;
                                break;
                            }
                        }
                        h1 = off - r0 + e;
                    }
                }
                h0 = off - r0;
            } else if MOVING {
                // SCRUB tracks its read positions too. Each moves by the
                // loop's step and the finger's together, `sr`, which ramps
                // as both do. `h0` stays, for the event and the fade's gain.
                let mut r0 = if MIRROR { off - h0 } else { off + h0 };
                let (mut sr, srs) = if MIRROR {
                    (df.wrapping_sub(cur), ddf.wrapping_sub(step))
                } else {
                    (df.wrapping_add(cur), ddf.wrapping_add(step))
                };
                match self.fade {
                    None => {
                        while i < BLOCK_SIZE {
                            out[i] = v.read(r0);
                            cur = cur.wrapping_add(step);
                            sr = sr.wrapping_add(srs);
                            r0 = r0 + Pos(sr);
                            h0 = h0 + Pos(cur);
                            i += 1;
                            if h0.whole() >= ev {
                                hit = true;
                                break;
                            }
                        }
                    }
                    Some(f) => {
                        let mut r1 = if MIRROR { off - h1 } else { off + h1 };
                        while i < BLOCK_SIZE {
                            let a = v.read(r0);
                            g = f.gain(h0);
                            // The loop crawls near MOTION 0, where a linear
                            // fade's corners stand out: smoothstep.
                            out[i] = xmix(a, v.read(r1), g, f.power);
                            cur = cur.wrapping_add(step);
                            sr = sr.wrapping_add(srs);
                            r0 = r0 + Pos(sr);
                            r1 = r1 + Pos(sr);
                            h0 = h0 + Pos(cur);
                            i += 1;
                            if h0.whole() >= ev {
                                hit = true;
                                break;
                            }
                        }
                        h1 = if MIRROR { r0 + h0 - r1 } else { r1 - r0 + h0 };
                    }
                }
                df = if MIRROR {
                    sr.wrapping_add(cur)
                } else {
                    sr.wrapping_sub(cur)
                };
                off = if MIRROR { r0 + h0 } else { r0 - h0 };
            } else {
                // LOOP, and PING-PONG going up: the frame is the source's.
                match self.fade {
                    None => {
                        while i < BLOCK_SIZE {
                            out[i] = v.read(h0);
                            cur = cur.wrapping_add(step);
                            h0 = h0 + Pos(cur);
                            i += 1;
                            if h0.whole() >= ev {
                                hit = true;
                                break;
                            }
                        }
                    }
                    Some(f) => {
                        while i < BLOCK_SIZE {
                            let a = v.read(h0);
                            g = f.gain(h0);
                            // A smoothstep, as SCRUB's: a tiny loop's linear
                            // fade bent in one sample at its ends (private #385).
                            out[i] = xmix(a, v1.read(h1), g, f.power);
                            cur = cur.wrapping_add(step);
                            h0 = h0 + Pos(cur);
                            h1 = h1 + Pos(cur);
                            i += 1;
                            if h0.whole() >= ev || h1.whole() >= s1 {
                                hit = true;
                                break;
                            }
                        }
                    }
                }
            }
            if hit {
                (self.heads[0].pos, self.heads[1].pos) = (h0, h1);
                (self.gain, self.off) = (g, off);
                if MOVING {
                    self.set_df(df);
                }
                if self.heads[0].pos.whole() < self.event {
                    // The run's stop, not an event.
                    return (i, cur);
                }
                let fading = self.fade.is_some();
                self.on_event(k);
                // A fade that starts here picks its second head's view
                // where it starts (a prefetched wrap's slot): back out.
                let starts = !fading && self.fade.is_some();
                // A wrap or a fade's start on a whole row stays: back out,
                // `render_heads` would hand this run the same views and
                // stops, and call it again in the same frame (`leaves`
                // false) with the same state, which is all it reloads
                // here. A tiny loop wraps every few samples (private #793). SCRUB
                // still backs out: its finger is reloaded as it was set,
                // so staying would be the same bits too (the hash test's
                // tiny SCRUB loops agree), but it is left as it ran.
                if self.leaves(MIRROR) || ((self.jumped || starts) && (MOVING || !whole)) {
                    return (i, cur);
                }
                [h0, h1] = self.heads.map(|h| h.pos);
                (ev, g, off) = (at(self.event), self.gain, self.off);
            }
        }
        (self.heads[0].pos, self.heads[1].pos) = (h0, h1);
        (self.gain, self.off) = (g, off);
        if MOVING {
            self.set_df(df);
        }
        (i, cur)
    }

    /// After an event, `run`'s frame no longer fits: the frame flipped, a
    /// flip fades, or a slow run starts. Out of line, so `run`'s loops
    /// compile as before the flip.
    #[inline(never)]
    fn leaves(&self, mirror: bool) -> bool {
        self.mirror() != mirror
            || self.flipping()
            || self.ghost().is_some()
            || self.turning().is_some()
    }

    /// PING-PONG's slow samples: turns (`turning`), where the head slows to
    /// a stop at the edge and comes back, its step scaled by a Q16
    /// `|2·th − 2k − 1| · unit`; and a clamp (`GHOST`), where the head left
    /// outside plays on its way while the output fades, by the sample, to
    /// the head inside. Turns keep their bounds while a clamp fades.
    ///
    /// A short loop turns every few samples, so turns, flips and the next
    /// turn's start run here, one after another, without returning. It
    /// returns at the block's end, when a clamp starts or ends (`GHOST`
    /// changes), or when a turn ends with the next edge beyond the block
    /// (the plain run takes the pass).
    #[cold]
    #[inline(never)]
    pub(super) fn run_slow<const GHOST: bool>(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        v: &SourceView<'_>,
        (mut i, mut cur, step): (usize, u64, u64),
        k: &AtWrap<'_>,
    ) -> (usize, u64) {
        let dg = self.pp().map_or(0.0, |pp| pp.clamp_dg);
        let mut gh = self.ghost().unwrap_or(Ghost {
            pos: Pos(0),
            hold: None,
            back: false,
            done: 0,
            len: 1,
        });
        let mut g = self.gain;
        while i < BLOCK_SIZE {
            let (mirror, off) = (self.mirror(), self.off);
            // The head's read position, moving down in a mirrored frame.
            let mut r = self.real(self.heads[0].pos);
            let turning = self.turning();
            let mut t = turning.unwrap_or(Turn {
                k: 0,
                th: 1,
                unit: 0,
            });
            // A step's scale in Q16: the distance from the stop, falling to
            // it (where the half ends) and rising after it, `2 · unit` a
            // sample either way.
            let num = 2 * t.th as i64 - 2 * t.k as i64 - 1;
            let mut fq = num.unsigned_abs() * t.unit as u64;
            let dfq = if num > 0 {
                (2 * t.unit as u64).wrapping_neg()
            } else {
                2 * t.unit as u64
            };
            // Samples until the turn's half ends or the clamp does.
            let mut left = BLOCK_SIZE - i;
            if turning.is_some() {
                let to = if t.k < t.th { t.th } else { 2 * t.th };
                left = left.min((to - t.k) as usize);
            }
            if GHOST {
                left = left.min((gh.len - gh.done) as usize);
            }
            let (start, stop) = (i, i + left);
            // `h ≥ event`, in `r`.
            let ev = (self.event as i64) << 32;
            let rev = (off.0 as i64).wrapping_sub(ev);
            let mut hit = false;
            while i < stop {
                let mut y = v.read(r);
                if GHOST {
                    g += dg;
                    let a = v.read(gh.pos);
                    y = a + g * (y - a);
                }
                out[i] = y;
                cur = cur.wrapping_add(step);
                let mut s = Pos(cur);
                if turning.is_some() {
                    s = Pos((cur >> 16) * fq);
                    fq = fq.wrapping_add(dfq);
                }
                r = if mirror { r - s } else { r + s };
                if GHOST {
                    gh.pos = if gh.back { gh.pos - s } else { gh.pos + s };
                }
                i += 1;
                if turning.is_none()
                    && (if mirror {
                        r.0 as i64 <= rev
                    } else {
                        r.0 as i64 >= ev
                    })
                {
                    hit = true;
                    break;
                }
            }
            if let (true, Some(held)) = (GHOST, gh.hold) {
                hold(&mut out[start..i], held, g, dg);
            }
            let n = (i - start) as u32;
            let h = if mirror { off - r } else { r };
            self.heads[0].pos = h;
            if GHOST {
                gh.done += n;
                if gh.done >= gh.len {
                    // The clamp is done: the plain run takes over.
                    self.set_ghost(None);
                    self.gain = 0.0;
                    if turning.is_some() {
                        t.k += n as u16;
                        self.set_turning(Some(t));
                        self.end_half(t, k);
                    }
                    if hit || (turning.is_some() && self.turning().is_none()) {
                        self.on_event(k);
                    }
                    return (i, cur);
                }
                // An event may retarget the fade (`fade_from`): it reads
                // the fade's state from `self`, and it comes back here.
                self.set_ghost(Some(gh));
                self.gain = g;
            }
            if turning.is_some() {
                t.k += n as u16;
                self.set_turning(Some(t));
                if self.end_half(t, k) && !GHOST && self.ghost().is_some() {
                    // A clamp started at the flip.
                    return (i, cur);
                }
                if self.turning().is_none() && !GHOST {
                    // The turn is over: on to the next edge, here if it is
                    // within the block, else in the plain run.
                    let to = self.event.saturating_sub(self.heads[0].pos.whole());
                    if to as f32 > self.v * (BLOCK_SIZE - i) as f32 {
                        return (i, cur);
                    }
                }
            }
            if hit || (turning.is_some() && self.turning().is_none()) {
                self.on_event(k);
                if !GHOST && self.ghost().is_some() {
                    return (i, cur);
                }
            }
            if let (true, Some(h)) = (GHOST, self.ghost()) {
                (gh, g) = (h, self.gain);
            }
        }
        if GHOST {
            self.set_ghost(Some(gh));
            self.gain = g;
        }
        (i, cur)
    }
}
