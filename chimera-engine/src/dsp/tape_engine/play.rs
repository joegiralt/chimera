// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::BLOCK_SIZE;

use super::read::Descriptor;
use super::span::{Reads, StreamRow};
use crate::source_table::GateView;
use crate::stream::cursor::{DROP_FADE, Duck, HeadIdx, Wrap};
use crate::stream::port::StreamPort;
use crate::stream::units::{SourceFrame, SourceRate};

use super::{Note, Row, TapeDeck, TapeEngineParams};

impl TapeDeck {
    /// `render` from the latched source's row this block. While a closed
    /// gate moves it, the block is silent and the note waits; a row gone
    /// (retired and compacted) ends it (`GateView::bytes`), as does one
    /// re-stored under the id with fewer frames than the note latched.
    pub fn play(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        p: &TapeEngineParams,
        src: &GateView<'_>,
        sample_rate: u32,
        mut streams: Option<&mut StreamPort<'_, '_>>,
    ) {
        self.follow_drag(p, sample_rate);
        let v = match self.row_of(src) {
            Some(Row::Streamed(held, d)) => {
                self.play_streamed(out, p, (held, d, src), sample_rate, streams);
                return;
            }
            Some(Row::Whole(v)) => Some(v),
            None => None,
        };
        if let Some(v) = v {
            if let Note::Gated { waited } = self.state {
                self.start_from(
                    self.note,
                    p,
                    src,
                    sample_rate,
                    streams.as_deref_mut(),
                    waited,
                );
            } else if v.frames() < self.n || self.fed() {
                self.end();
            } else if let Some(q) = self.moved_start(p) {
                self.once_on(self.note, &q, &v, sample_rate);
            }
            self.render(out, p, &v, sample_rate);
        } else {
            out.fill(0.0);
            if !self.src.is_some_and(|id| src.moving(id)) {
                self.end();
            } else if let Note::Gated { waited } = &mut self.state {
                *waited = waited.saturating_add(1);
            }
        }
        self.end_stream(streams);
    }

    /// ONE's START as the note's first block plays it, its
    /// routes on (VEL, NOTE, an LFO: private #698) differs from the stored one its
    /// note-on latched: the head starts there instead, before a sample has
    /// played. START latches there, kept on its own side of END: a route
    /// never flips a hit to reverse, nor asks a streamed one to read back
    /// (`needs_ram` passed on the stored START). `p` with that START.
    fn moved_start(&mut self, p: &TapeEngineParams) -> Option<TapeEngineParams> {
        if !(self.first && self.is_active() && self.one()) {
            return None;
        }
        let start = if self.start <= p.end {
            p.start.min(p.end)
        } else {
            p.start.max(p.end)
        };
        if start == self.start {
            return None;
        }
        self.start = start;
        Some(TapeEngineParams { start, ..*p })
    }

    /// A streamed note that ended drops its slots. With no port to drop
    /// them through, the note still ends: the voice's ring is the
    /// instrument's to drop (`streams` false).
    fn end_stream(&mut self, streams: Option<&mut StreamPort<'_, '_>>) {
        if let Note::Ending(_) = self.state {
            self.state = Note::Idle;
            if let Some(port) = streams {
                self.cursor.stop(port);
            }
        }
    }

    /// `play` on a streamed row: with no rings to read through, nothing
    /// plays, and a streamed note ends.
    #[inline(never)]
    fn play_streamed(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        p: &TapeEngineParams,
        (held, d, src): (&[u8], Descriptor, &GateView<'_>),
        sample_rate: u32,
        streams: Option<&mut StreamPort<'_, '_>>,
    ) {
        let Some(port) = streams else {
            out.fill(0.0);
            self.state = Note::Idle;
            return;
        };
        if let Note::Gated { waited } = self.state {
            self.start_from(self.note, p, src, sample_rate, Some(&mut *port), waited);
        }
        let row = self
            .stream_of(port)
            .and_then(|st| self.row((held, d), st.frames));
        match row {
            Some(row) if self.streams() && row.frames() >= self.n => {
                if let Some(q) = self.moved_start(p)
                    && let Some(stream) = self.stream_of(port)
                {
                    // Warm if START's head holds the new start, else cold.
                    self.once_on(self.note, &q, &row.silent(), sample_rate);
                    let at = self.heads[0].pos.whole();
                    let head = row.head(HeadIdx::Start);
                    self.cursor
                        .start(SourceFrame::new(at), self.inc_cap(), head, stream, port);
                }
                self.stream_block(out, p, row, sample_rate, port);
            }
            _ => {
                self.end();
                self.last = 0.0;
                out.fill(0.0);
            }
        }
        self.end_stream(Some(port));
    }

    /// A streamed note's block (slice 1 § 7.3): heads re-staged under the
    /// cursor start it again there; the cursor plans the block's spans, the
    /// model reads them, its output takes the cursor's gain; a LOOP wrap
    /// the cursor's head doesn't hold starts it on the loop-start head.
    fn stream_block(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        p: &TapeEngineParams,
        row: StreamRow<'_>,
        sample_rate: u32,
        port: &mut StreamPort<'_, '_>,
    ) {
        // Admission paid for faster (a knob, a glide, a re-snap: private #595):
        // the cursor plans for it from here.
        debug_assert!(self.fed(), "a stream's block off a stream");
        let rate = self.stream().map_or(SourceRate::MIN, |s| s.rate);
        if let Some(r) = port.ratio_max
            && Self::cap_at(rate, r, sample_rate) > self.inc_cap()
        {
            self.set_cap(Self::cap_at(rate, r, sample_rate));
            self.cursor.raise(self.inc_cap());
        }
        if let Some(h) = self.cursor.head()
            && row.head(h.idx) != Some(h)
        {
            let at = self.heads[0].pos.whole();
            self.cursor
                .jump(SourceFrame::new(at), self.inc_cap(), row.head(h.idx), port);
        }
        let h = self.heads[0].pos;
        // The next wrap's reads: off the RAM heads (POSITION, LENGTH, DRIFT
        // or a route moved the loop), the cursor prefetches them a pass
        // ahead into the slots the pass's end frees (private #698).
        let next = self.lp().then(|| self.next_reads());
        let off_heads = next.is_some() && !self.lands(&row);
        self.cursor
            .expect(next.filter(|_| off_heads).map(|(from, to)| Wrap {
                last: SourceFrame::new(self.bounds.le().saturating_sub(1)),
                fade: SourceFrame::new(self.bounds.fade_at()),
                from: SourceFrame::new(from),
                to: SourceFrame::new(to),
            }));
        let plan = self
            .cursor
            .plan(f64::from(h.whole()) + f64::from(h.frac()), port);
        self.set_cap(plan.inc_max);
        let mut reads = Reads::streamed(&plan, &row, &self.cursor, &*port.turn, port.voice, next);
        let fading = self.fade.is_some();
        let mute = fading && self.stream().is_some_and(|s| s.mute);
        if !fading {
            self.set_mute(false);
        } else if mute {
            reads.mute_second();
        }
        // The second head runs out of what's landed within the block and a
        // fade: the voice fades out first, as before a cold wrap.
        let out_soon = |last: u32| {
            let h1 = self.heads[1].pos.whole() as f32;
            h1 + self.inc_cap().get() * (BLOCK_SIZE + DROP_FADE.get() as usize) as f32
                >= last as f32
        };
        if self.lp() && fading && reads.short.is_some_and(out_soon) {
            self.cursor.duck(Duck::Out);
            self.ducked = true;
        } else if self.lp() && (!reads.landed || mute) {
            // The prefetch hasn't landed (a pass shorter than the card's
            // read, a burst): the fade's second head reads silence, and the
            // voice fades out before the wrap, which starts cold (spec §
            // 5.7: drop-outs fade).
            let left = self.bounds.le().saturating_sub(h.whole()) as f32;
            if left <= self.inc_cap().get() * (BLOCK_SIZE + DROP_FADE.get() as usize) as f32 {
                self.cursor.duck(Duck::Out);
                self.ducked = true;
            }
        } else if core::mem::take(&mut self.ducked) {
            self.cursor.duck(Duck::In);
        }
        self.render_reads(out, p, &reads, sample_rate);
        // A fade that started into silence stays silent to its end.
        if !fading && self.fade.is_some() && !reads.landed {
            self.set_mute(true);
        }
        if core::mem::take(&mut self.jumped) {
            self.ducked = false;
            let at = self.heads[0].pos.whole();
            let held = self
                .cursor
                .head()
                .and_then(|h| row.head_span(h.idx))
                .is_some_and(|s| s.holds(at));
            if !held {
                self.cursor.jump(
                    SourceFrame::new(at),
                    self.inc_cap(),
                    row.head(HeadIdx::Loop),
                    port,
                );
            }
        }
    }
}
