// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::{BLOCK_SIZE, MidiNote};

use super::heads::at;
use super::read::{Descriptor, SourceView};
use super::span::StreamRow;
use crate::project::SourceId;
use crate::source_table::GateView;
use crate::stream::admit::ReadRatio;
use crate::stream::cursor::{BLOCK, HeadIdx, Streamed};
use crate::stream::port::StreamPort;
use crate::stream::units::Frames;
use crate::stream::units::{Cents, Inc, SourceFrame, SourceRate};

use super::{Note, Row, Stream, TapeDeck, TapeEngineParams, inc, params, span, wave};

impl TapeDeck {
    /// `note_on` on the latched source through the block's view. With no
    /// source to read, or one `p`'s model can't play (`wave::playable`), the
    /// engine stays idle. One a closed gate moves waits, active and silent,
    /// and starts on the first block after the gate opens (`play`). A
    /// streamed source plays through `streams` (`start_streamed`).
    pub fn start(
        &mut self,
        note: u8,
        p: &TapeEngineParams,
        src: &GateView<'_>,
        sample_rate: u32,
        streams: Option<&mut StreamPort<'_, '_>>,
    ) {
        self.start_from(MidiNote::clamped(note), p, src, sample_rate, streams, 0);
    }

    /// `start`, a gated note `waited` blocks after its note-on.
    pub(super) fn start_from(
        &mut self,
        note: MidiNote,
        p: &TapeEngineParams,
        src: &GateView<'_>,
        sample_rate: u32,
        mut streams: Option<&mut StreamPort<'_, '_>>,
        waited: u32,
    ) {
        if self.fed()
            && let Some(port) = streams.as_deref_mut()
        {
            self.cursor.stop(port);
        }
        let v = match self.row_of(src) {
            Some(Row::Streamed(held, d)) => {
                self.start_streamed(note, p, (held, d), (sample_rate, waited), streams);
                return;
            }
            Some(Row::Whole(v)) => Some(v),
            None => None,
        };
        match v {
            Some(v) if wave::playable(p.takes(), &v) => {
                self.note_on(note.get(), p, &v, sample_rate);
                self.run_tape(waited);
            }
            None if self.src.is_some_and(|id| src.moving(id)) => {
                self.note = note;
                if self.tape_machine() != p.way() {
                    self.machine = Self::idle_machine(p.way());
                }
                self.hold = params::hold(p);
                self.state = Note::Gated { waited: 0 };
            }
            _ => self.state = Note::Idle,
        }
    }

    /// A note on a streamed row (slice 1 § 7): WALK ONE or a forward LOOP
    /// only, through the voice's rings. Its window is worked out over the
    /// file's frames; the cursor starts on START's head, cold if that
    /// doesn't hold where the head starts.
    #[inline(never)]
    fn start_streamed(
        &mut self,
        note: MidiNote,
        p: &TapeEngineParams,
        held: (&[u8], Descriptor),
        (sample_rate, waited): (u32, u32),
        streams: Option<&mut StreamPort<'_, '_>>,
    ) {
        self.state = Note::Idle;
        let (Some(port), None) = (streams, params::needs_ram(p)) else {
            return;
        };
        let Some(stream) = self.stream_of(port) else {
            return;
        };
        let Some(row) = self.row(held, stream.frames) else {
            return;
        };
        let Some(head) = row.head_span(HeadIdx::Start) else {
            return;
        };
        // Reads nothing: the window from the file's frames and the rate.
        self.note_on(note.get(), p, &head.view, sample_rate);
        let rate = row.desc().rate();
        let r = port.ratio_max.unwrap_or_else(|| self.own_ratio(note));
        self.state = Note::Streamed(Stream {
            rate,
            inc_cap: Self::cap_at(rate, r, sample_rate),
            mute: false,
        });
        if waited > 0 {
            self.catch_up(waited, sample_rate);
            if !self.is_active() {
                // Ended before its cursor started: nothing to stop.
                self.state = Note::Idle;
                return;
            }
        }
        let at = self.heads[0].pos.whole();
        self.cursor.start(
            SourceFrame::new(at),
            self.inc_cap(),
            row.head(HeadIdx::Start),
            stream,
            port,
        );
    }

    /// A streamed note's cap at `rate` and read ratio `r`, frames a sample.
    pub(super) fn cap_at(rate: SourceRate, r: ReadRatio, sample_rate: u32) -> Inc {
        Inc::new(f32::from(rate) / sample_rate as f32 * r.get())
    }

    /// An unbilled port's ratio (the bench's, the deck tests'): `note` at
    /// its pitch, and wow. SLICE NOTE plays at ROOT.
    fn own_ratio(&self, note: MidiNote) -> ReadRatio {
        let root = if self.at_root {
            Cents::new(f32::from(note.get()) * 100.0)
        } else {
            self.root
        };
        let wow = crate::stream::admit::WOW_CENTS.get();
        crate::stream::admit::ratio_max(note, root, Cents::new(self.pitch.get() + wow), Cents::ZERO)
    }

    /// TRON's tape run on by `blocks` a note waited, streamed or whole
    /// (private #760): false, the note ended, if it ran out meanwhile.
    fn run_tape(&mut self, blocks: u32) -> bool {
        match self.tape.after(blocks.saturating_mul(BLOCK)) {
            Some(tape) => {
                self.tape = tape;
                true
            }
            None => {
                self.end();
                false
            }
        }
    }

    /// A note that waited `blocks` on a moving source plays from where
    /// tape time has reached (private #595), its cursor starting there, cold if no
    /// head holds it: ONE to its end, LOOP up to its first event (a gate
    /// moves for a few blocks). TRON's tape ran on meanwhile (private #760).
    fn catch_up(&mut self, blocks: u32, sample_rate: u32) {
        let Some(&Stream { rate, .. }) = self.stream() else {
            return;
        };
        if !self.run_tape(blocks) {
            return;
        }
        let i = inc(
            rate,
            self.note,
            Cents::new(self.pitch.get() + self.tune().get()),
            self.root,
            sample_rate,
        )
        .get();
        // `as` saturates: never past `u32`.
        let frames = (blocks as f32 * BLOCK_SIZE as f32 * i) as u32;
        let to = self.heads[0].pos.whole().saturating_add(frames);
        let to = if let Some(&o) = self.once_state() {
            if to >= o.end {
                self.end();
                return;
            }
            to
        } else {
            to.min(self.event.saturating_sub(1))
                .max(self.heads[0].pos.whole())
        };
        for h in &mut self.heads {
            h.pos = at(to);
        }
    }

    /// What the next wrap reads, `from..=to`: the fade's second head from
    /// where it starts (`heads::plan`: the fade's length before the next
    /// loop, or from its start, folded), through the wrap's landing and a
    /// block's travel and the taps after it.
    pub(super) fn next_reads(&self) -> (u32, u32) {
        let travel = libm::ceilf(self.inc_cap().get() * BLOCK_SIZE as f32) as u32 + 3;
        let le = self.bounds.le();
        if self.fade.is_some() {
            let h1 = self.heads[1].pos.whole();
            let rem = le.saturating_sub(self.heads[0].pos.whole());
            return (h1, h1.saturating_add(rem + travel));
        }
        // Put off to a later event, or this block's.
        let (b, at) = match self.pending {
            Some(n) => (n.b, self.event.min(le)),
            None => (self.next, self.bounds.fade_at()),
        };
        let rem = le.saturating_sub(at);
        let from = if rem <= b.ls().saturating_sub(self.ws) {
            b.ls() - rem
        } else {
            b.ls()
        };
        (from, from.saturating_add(rem + travel))
    }

    /// The next wrap lands on a head: the fade's second head reads it from
    /// `XFADE` before the loop, and the head after the wrap from there on.
    pub(super) fn lands(&self, row: &StreamRow<'_>) -> bool {
        let (from, to) = self.next_reads();
        let holds = |s: Option<span::Span<'_>>| s.is_some_and(|s| s.holds(from) && s.holds(to));
        holds(row.head_span(HeadIdx::Loop))
            || holds(self.cursor.head().and_then(|h| row.head_span(h.idx)))
    }

    /// The latched source's stream: its file's frames from the card's
    /// lookup by its own id, never the Part's (private #594).
    pub(super) fn stream_of(&self, port: &StreamPort<'_, '_>) -> Option<Streamed> {
        let id = self.src?;
        Some(Streamed {
            id,
            frames: (port.frames)(id)?,
        })
    }

    pub(super) fn row<'v>(
        &self,
        (held, d): (&'v [u8], Descriptor),
        frames: Frames,
    ) -> Option<StreamRow<'v>> {
        let row = StreamRow::new(held, d, frames)?;
        #[cfg(any(test, feature = "test-support"))]
        if self.strict {
            return Some(row.strict());
        }
        Some(row)
    }

    /// Streamed notes read strict views, every tap checked: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn strict_spans(&mut self) {
        self.strict = true;
    }

    /// SLICE NOTE plays at ROOT: the cents that take the note there.
    pub(super) fn tune(&self) -> Cents {
        if self.at_root {
            Cents::new(self.root.get() - f32::from(self.note.get()) * 100.0)
        } else {
            Cents::ZERO
        }
    }

    /// A note-on on `p` and `id` (a Part's) plays nothing: no source, an
    /// absent one (its row empty, the gate open), one `p`'s model can't
    /// play, or a streamed one `p` needs in RAM (`needs_ram`). One a closed
    /// gate moves isn't refused: it waits (`start`). Refused, it is never
    /// allocated (spec § 2).
    pub fn refuses(p: &TapeEngineParams, id: Option<SourceId>, src: &GateView<'_>) -> bool {
        let Some(id) = id else {
            return true;
        };
        if src.moving(id) {
            return false;
        }
        let Some(held) = src.bytes(id) else {
            return true;
        };
        match Descriptor::from_bytes(held) {
            Some(d) if d.is_streamed() => params::needs_ram(p).is_some(),
            Some(d) => !SourceView::of(held, d).is_some_and(|v| wave::playable(p.takes(), &v)),
            None => true,
        }
    }
}
