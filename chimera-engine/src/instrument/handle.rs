// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::card_bus::CardFault;
use chimera_hal::units::StreamCount;

#[cfg(any(test, feature = "test-support"))]
use super::NO_SOURCES;
#[cfg(feature = "tape")]
use super::Streaming;
use super::{
    AdmitDoor, AudioShared, HeldKeys, Instrument, NoteOrigin, Onsets, Paid, Plays, SYMPATHETIC,
    Waiting, admission,
};
use crate::dsp::engines::SlotKind;
use crate::dsp::tape_engine::{COST_STREAM, TapeEngine};
use crate::dsp::voice::Voice;
#[cfg(any(test, feature = "test-support"))]
use crate::hw::MAX_VOICES;
use crate::hw::{Cost, MAX_PARTS};
use crate::note_queue::{InEvent, NoteEvent, NoteKind, Turn};
use crate::params::EngineType;
use crate::project::PartId;
use crate::source_table::GateView;
#[cfg(feature = "tape")]
use crate::stream::admit::Age;
#[cfg(any(test, feature = "test-support"))]
use crate::stream::admit::Bill;
use crate::stream::port::{CtxBase, NoPorts, Port, VoicePorts};
use crate::stream::stats::StreamStats;
use crate::voice_alloc::{Place, VoiceIdx, VoiceSet};

impl Instrument {
    /// A played key or MIDI note, with no pool behind it (`NO_SOURCES`):
    /// tests only, so no shell mutes TAPE by calling it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn handle(&mut self, ev: NoteEvent, shared: &AudioShared) {
        self.handle_with(ev, shared, &NO_SOURCES);
    }

    /// A played key or MIDI note: `handle_from_with` `NoteOrigin::Live`.
    pub fn handle_with(&mut self, ev: NoteEvent, shared: &AudioShared, src: &GateView<'_>) {
        self.handle_from_with(ev, shared, NoteOrigin::Live, src);
    }

    /// `handle_from_with` with no pool behind it (`NO_SOURCES`): tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn handle_from(&mut self, ev: NoteEvent, shared: &AudioShared, from: NoteOrigin) {
        self.handle_from_with(ev, shared, from, &NO_SOURCES);
    }

    /// A note-on on Part `part` plays nothing (`TapeEngine::refuses`): a
    /// TAPE Part with no source, an absent one, one its model can't play
    /// through this block's `src`, or a streamed one it needs in RAM. The
    /// allocator is never asked.
    pub fn refuses(&self, part: usize, shared: &AudioShared, src: &GateView<'_>) -> bool {
        let a = &shared.parts[part % MAX_PARTS];
        a.params.engine() == EngineType::Tape && TapeEngine::refuses(a.params.tape(), a.source, src)
    }

    /// `f` on admission's door (`AdmitDoor`): bank 2's through the door
    /// with `bank2`, `None` closed; this build's own without; never
    /// without TAPE, where nothing streams.
    #[inline(always)]
    pub(super) fn admission<R>(f: impl FnOnce(&AdmitDoor) -> R) -> Option<R> {
        #[cfg(feature = "bank2")]
        return crate::bank2::DOOR_CELL.with(|d| f(&d.admit));
        #[cfg(all(feature = "tape", not(feature = "bank2")))]
        return Some(f(&Self::ADMIT));
        #[cfg(not(feature = "tape"))]
        {
            let _ = f;
            None
        }
    }

    /// Whether the drain plays live `ev` this block or leaves it queued
    /// (`AdmitDoor::onset`, ADR 0366): only a note-on ever waits.
    #[inline(always)]
    pub fn onset(&self, onsets: &mut Onsets, ev: InEvent, shared: &AudioShared) -> Turn {
        match ev {
            InEvent::Note(
                note @ NoteEvent {
                    kind: NoteKind::On(_),
                    ..
                },
            ) => Self::admission(|d| d.onset(self, onsets, note, shared)).unwrap_or(Turn::Now),
            InEvent::Note(NoteEvent {
                kind: NoteKind::Off,
                ..
            })
            | InEvent::Bend(_)
            | InEvent::Sustain(_)
            | InEvent::Mode(_)
            | InEvent::Rt(_)
            | InEvent::Expr(_) => Turn::Now,
        }
    }

    /// What a note on Part `p` asks of the card (`AdmitDoor::bill`); a
    /// Part that doesn't play TAPE asks nothing.
    fn stream_bill(
        &self,
        p: PartId,
        shared: &AudioShared,
        src: &GateView<'_>,
        at: admission::BillAt,
    ) -> Option<Paid> {
        if shared.parts[p.index()].params.engine() != EngineType::Tape {
            return None;
        }
        Self::admission(|d| d.bill(self, p, shared, src, at)).flatten()
    }

    /// What a note on Part `p` bills for its loop over its TAPE model's
    /// (`AdmitDoor::loop_extra`, ADR 0211); nothing off TAPE.
    fn loop_bill(
        &self,
        p: PartId,
        shared: &AudioShared,
        src: &GateView<'_>,
        at: admission::BillAt,
    ) -> Cost {
        if shared.parts[p.index()].params.engine() != EngineType::Tape {
            return Cost::ZERO;
        }
        Self::admission(|d| d.loop_extra(self, p, shared, src, at)).unwrap_or(Cost::ZERO)
    }

    /// Once a block, before the voices render: the streamed notes'
    /// re-bill (`AdmitDoor::refresh`).
    pub(super) fn refresh_bills(
        &mut self,
        shared: &AudioShared,
        src: &GateView<'_>,
        stats: Option<&StreamStats>,
    ) {
        Self::admission(|d| d.refresh(self, shared, src, stats));
    }

    /// The voice a note-on books: a streamed note through admission
    /// (`AdmitDoor::pick`), any other the plain pick. Returns what the
    /// note is paid; `None`: refused, counted.
    #[optimize(size)]
    fn pick_admitted(
        &mut self,
        at: admission::PickAt,
        costs: (Cost, bool),
        stream: Option<Paid>,
        ctx: (Option<&StreamStats>, CardFault),
    ) -> Option<(VoiceIdx, Option<Paid>)> {
        if let Some(new) = stream
            && let Some(r) = Self::admission(|d| d.pick(self, at, costs, new, ctx))
        {
            return r;
        }
        // A Part's first note short only its term: one more voice fades.
        let picked = self
            .pick_one(at, costs.0, (VoiceSet::ALL, at.high_first))
            .or_else(|| Self::admission(|door| door.make_room(self, at, costs.0)).flatten());
        if picked.is_none() {
            self.alloc.refuse();
        }
        picked.map(|voice| (voice, None))
    }

    /// The allocator's pick for a note-on (`Allocator::pick_where`), among
    /// voices of its origin, within `within` (a streamed note's are the
    /// voices that have rings, `VoiceSet::STREAMING`). Bank 1's: its filter
    /// is a `dyn Fn`, whose table bank 1 holds.
    pub(super) fn pick_one(
        &mut self,
        at: admission::PickAt,
        cost: Cost,
        (within, high_first): (VoiceSet, bool),
    ) -> Option<VoiceIdx> {
        let reserved = self.reserved() + self.entry_terms(at.part);
        let origins = &self.note_origin;
        self.alloc
            .pick_where(
                at.part,
                at.mode,
                at.note,
                (cost, reserved),
                &|v| origins[v.index()] == at.origin,
                Place {
                    within,
                    high_first,
                    ..Place::ANY
                },
            )
            .filter(|&voice| self.fade_fits(voice, at.part, (cost, reserved)))
    }

    /// Voice `v`'s port this call, capped at what it is paid, only while
    /// admission bills the voice; a note never admitted reads nothing. Its
    /// deck finds its own source's file (private #594).
    pub(super) fn port_of(&self, v: usize) -> Port {
        let st = &self.streaming[v];
        match st.billed() {
            Some(_) => Port::On(st.paid.map(|p| p.ratio)),
            None => Port::Off,
        }
    }

    /// Voices playing a streamed note now: the card's load.
    pub fn streaming(&self) -> Option<StreamCount> {
        let n = self.voices.iter().filter(|v| v.streams()).count();
        // At most `STREAM_VOICES`, which `StreamCount::MAX` is.
        StreamCount::new(n as u8)
    }

    /// A block on voice `v`'s stream: its age (from its release, or its
    /// start while held; a shed voice the oldest of all), and the end of a
    /// fade it was billed for.
    #[cfg(feature = "tape")]
    pub(super) fn age_stream(&mut self, vi: VoiceIdx) {
        let v = vi.index();
        let s = *self.alloc.slot(vi);
        let st = &mut self.streaming[v];
        let level = self.voices[v].level();
        st.age = if s.dying() {
            Age::DYING
        } else {
            st.age.after_block(s.held(), level)
        };
        if !self.voices[v].fading() {
            st.fading = None;
        }
    }

    #[cfg(not(feature = "tape"))]
    #[inline(always)]
    pub(super) fn age_stream(&mut self, _: VoiceIdx) {}

    /// The voices' bills as admission counts them: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn stream_bills(&self) -> [Option<Bill>; MAX_VOICES] {
        self.streaming.map(|s| s.billed())
    }

    /// The sources the voices read or will (spec § 4): each active voice's
    /// latched source, fading or not, the one a note queued behind its
    /// fade latched (`Voice::reads`), and a note waiting for another
    /// Part's fade. Stored once a block, it holds compaction off.
    pub fn source_mask(&self) -> u32 {
        let voices = self.voices.iter().flat_map(Voice::reads);
        let waiting = self.waiting.iter().map(|w| w.and_then(|w| w.source));
        voices
            .chain(waiting)
            .flatten()
            .fold(0, |m, id| m | id.bit())
    }

    /// Note-on: play on every Part listening on the channel, a live key
    /// snapped per Part while ORBIT runs. Note-off: release the voices this
    /// channel, `from` and the key started. A Poly re-strike takes back
    /// only `from`'s own voice of the note. A note-on judges against the
    /// Parts' costs worked out once for the block's snapshot (`recost`), so
    /// a burst, admitted or refused, costs them once.
    pub fn handle_from_with(
        &mut self,
        ev: NoteEvent,
        shared: &AudioShared,
        from: NoteOrigin,
        src: &GateView<'_>,
    ) {
        self.handle_streamed(ev, shared, from, src, &mut NoPorts);
    }

    /// `handle_from_with`, a streamed note starting through its voice's
    /// port from `ports` (slice 1 § 7.1).
    #[expect(
        clippy::too_many_lines,
        reason = "a streamed note-on, its steps in the order the audio takes them; splitting it is chimera#30"
    )]
    pub fn handle_streamed<P: VoicePorts>(
        &mut self,
        ev: NoteEvent,
        shared: &AudioShared,
        from: NoteOrigin,
        src: &GateView<'_>,
        ports: &mut P,
    ) {
        self.before_notes(shared);
        match ev.kind {
            NoteKind::On(vel) => {
                let live = from == NoteOrigin::Live;
                // Beside a streamed source, plain notes leave voices 0 to 7
                // (the rings') to it (ADR 0341).
                let high_first = Self::admission(|d| d.streams(shared, src)).unwrap_or(false);
                // A zone's member channel plays its master's Parts.
                // ORBIT's notes are on their Part's channel already.
                let heard = if live {
                    crate::mpe::master_of(shared.mpe, ev.channel)
                } else {
                    ev.channel
                };
                #[cfg(feature = "probe")]
                let t0 = crate::probe::now();
                // Judge the note against this block's patches, not the last.
                self.recost(shared);
                #[cfg(feature = "probe")]
                crate::probe::acc(0, crate::probe::now().wrapping_sub(t0));
                #[cfg(feature = "probe")]
                crate::probe::acc(3, 1);
                // The DRUM Parts' hits, out of line: no port's.
                self.drum_on(ev, heard, shared, from, src);
                for (q, part) in PartId::ALL.into_iter().zip(&shared.parts) {
                    let p = q.index();
                    if part.mix.channel != heard || part.params.engine() == EngineType::Drum {
                        continue;
                    }
                    if self.refuses(p, shared, src) {
                        if live {
                            crate::played::refused(q);
                        }
                        continue;
                    }
                    let mode = part.mix.mode();
                    // ORBIT's notes are snapped in their ring.
                    let note = match from {
                        NoteOrigin::Live => part.live_note(ev.note, self.harmony),
                        NoteOrigin::Orbit(_) => ev.note,
                    };
                    // KEYBOARD's spare keys sound nothing (ADR 0259).
                    if crate::tuning::silent(p, note.get()) {
                        continue;
                    }
                    #[cfg(feature = "probe")]
                    let t1 = crate::probe::now();
                    // ONE at RETRIG CUT: the note chokes the Part's others
                    // first, so its pick and admission take their room
                    // (shed voices go first) and nobody else's.
                    if part.params.engine() == EngineType::Tape
                        && crate::dsp::tape_engine::cuts(part.params.tape())
                    {
                        self.cut_part(q);
                    }
                    // A Part's first voice brings its knobs (ADR 0112).
                    let mut cost = self.costs[p].whole() + self.high_note(q, shared, note);
                    let at = admission::BillAt {
                        key: ev.note,
                        note,
                        source: part.source,
                    };
                    let stream = self.stream_bill(q, shared, src, at);
                    if stream.is_some() {
                        cost = cost + COST_STREAM;
                    }
                    let looped = self.loop_bill(q, shared, src, at);
                    cost = cost + looped;
                    let glides = part.params.pitch.steal_glide().is_some();
                    let pick = admission::PickAt {
                        part: q,
                        mode,
                        note,
                        origin: from,
                        high_first,
                    };
                    let Some((vi, stream)) = self.pick_admitted(
                        pick,
                        (cost, glides),
                        stream,
                        (ports.stats(), ports.fault()),
                    ) else {
                        continue;
                    };
                    let v = vi.index();
                    // Sympathetic: a free slot is promised to it, else it
                    // plays bare (ADR 0054). Another kind's promise goes when
                    // the voice triggers it, or rests (`Voice::trigger`,
                    // `Voice::rest`).
                    if SlotKind::of(&part.params) == SYMPATHETIC {
                        self.sym.alloc_mut().place(vi);
                    }
                    // A key whose note this Part's voice already holds, from
                    // this origin and channel, joins its held keys.
                    let was = *self.alloc.slot(vi);
                    let joins = was.held()
                        && !was.dying()
                        && was.part() == Some(q)
                        && was.note() == Some(note)
                        && self.note_origin[v] == from
                        && self.note_channel[v] == ev.channel;
                    let base = if joins {
                        self.held_keys[v]
                    } else {
                        HeldKeys::EMPTY
                    };
                    self.held_keys[v] = base.with(ev.note);
                    self.alloc.book(vi, q, mode, note, cost);
                    let waits = self.sounding[v] != Some(q) && self.voices[v].is_active();
                    // The key's tuning: a glide eases to it at its own pace,
                    // a strike starts on it.
                    let to = crate::tuning::offset(p, note.get());
                    let start = match part.params.pitch.steal_glide() {
                        Some(tau) if self.voices[v].is_active() => {
                            let keep = crate::tuning::keep_for(tau, self.sample_rate.get());
                            self.tuned.glide(v, to, keep)
                        }
                        _ => self.tuned.strike(v, to),
                    };
                    // A voice taken from another Part fades out on that
                    // Part's Sound before the note starts: billed what it
                    // was (a held Modal's extra in) till then (ADR 0091). A
                    // shed one's fade was never billed (ADR 0027).
                    if waits && !was.dying() {
                        self.alloc.fade_from(vi, was.cost());
                    }
                    // Sympathetic starts now only if the block's clear
                    // budget takes it and no note waits on it before; else
                    // it waits, as a steal does (spec § 4.8).
                    // It is judged at the block's render, after every
                    // note-on of the block has booked (ADR 0311): on its
                    // sounding voice as a pending strike, on an idle one as
                    // a waiting note; a stale engine fades out first.
                    let sym = !waits && SlotKind::of(&part.params) == SYMPATHETIC;
                    let starts = sym && self.voices[v].starts_now(&part.params, &self.sym);
                    let deferred = sym && !starts;
                    let pending = starts.then_some(if self.voices[v].is_active() {
                        Plays::Strike
                    } else {
                        Plays::Note
                    });
                    #[cfg(feature = "probe")]
                    let t2 = crate::probe::now();
                    #[cfg(feature = "probe")]
                    crate::probe::acc(1, t2.wrapping_sub(t1));
                    let voice = &mut self.voices[v];
                    let waited = self.waiting[v].take().is_some();
                    let queued = if waits || deferred {
                        // Another Part's sound fades out on its own bus and
                        // settings first; a Sympathetic note past the clear
                        // budget waits a block.
                        self.waiting[v] = Some(Waiting {
                            vel,
                            source: part.source,
                            plays: Plays::Note,
                        });
                        voice.kill()
                    } else if let Some(plays) = pending {
                        self.waiting[v] = Some(Waiting {
                            vel,
                            source: part.source,
                            plays,
                        });
                        false
                    } else {
                        self.sounding[v] = Some(q);
                        let base = CtxBase {
                            sym: &mut self.sym,
                            src,
                            part: q,
                            tune: self.tune + start,
                        };
                        // Unbilled, no port (`port_of`).
                        let port = match stream {
                            Some(p) => Port::On(Some(p.ratio)),
                            None => Port::Off,
                        };
                        ports.ctx(base, vi, port, |ctx| {
                            voice.note_on(note, vel, &part.params, part.source, ctx)
                        })
                    };
                    // The voice's old stream, if it fades out first on the
                    // same ring, counts until the fade ends.
                    #[cfg(feature = "tape")]
                    {
                        let old = self.streaming[v].billed();
                        self.streaming[v] = Streaming {
                            paid: stream,
                            fading: old.filter(|_| self.voices[v].fading()),
                            age: Age::FRESH,
                            capped: false,
                            looped,
                        };
                    }
                    #[cfg(not(feature = "tape"))]
                    let _ = looped;
                    #[cfg(feature = "probe")]
                    crate::probe::acc(2, crate::probe::now().wrapping_sub(t2));
                    // A note replaced before it sounded (ADR 0027).
                    if waited || queued {
                        self.alloc.dropped_unheard();
                    }
                    self.note_channel[v] = ev.channel;
                    self.note_origin[v] = from;
                    self.keys[v] = ev.note;
                    self.poly[v] = 0;
                    self.master[v] = heard;
                    let own = self.own_of(&self.owns(shared.mpe), v);
                    self.voices[v].ease_own(own, None);
                    // A key down again, or a steal, takes the voice back
                    // from the pedal.
                    self.sustained[v] = false;
                    self.resnap_to[v] = None;
                    if live {
                        // The UI's screensaver: the note as this Part sounds it.
                        let cents = libm::roundf(part.params.pitch.semitones() * 100.0) as i16;
                        crate::played::note_on(
                            ev.channel.get(),
                            q,
                            ev.note.get(),
                            vel.get(),
                            note.get(),
                            cents,
                        );
                    }
                }
            }
            NoteKind::Off => {
                if from == NoteOrigin::Live {
                    crate::played::note_off(ev.channel.get(), ev.note.get());
                }
                // By voice index: every held voice this channel and `from`
                // hold the key on (one per layered Part), let go with the
                // last of its keys.
                #[cfg(feature = "probe")]
                crate::probe::acc(5, 1);
                for vi in VoiceIdx::ALL {
                    let v = vi.index();
                    let s = *self.alloc.slot(vi);
                    if !(s.held()
                        && self.held_keys[v].contains(ev.note)
                        && self.note_channel[v] == ev.channel
                        && self.note_origin[v] == from)
                    {
                        continue;
                    }
                    self.held_keys[v] = self.held_keys[v].without(ev.note);
                    if let Some(left) = self.held_keys[v].latest() {
                        // A key still down names it now, its pressure
                        // unheard yet.
                        self.keys[v] = left;
                        self.poly[v] = 0;
                    } else if from == NoteOrigin::Live && self.pedal_down(self.master[v]) {
                        // The pedal holds it. ORBIT's rings are not the
                        // player's keys: they end on their own.
                        self.sustained[v] = true;
                    } else {
                        self.let_go(vi);
                    }
                }
            }
        }
    }
}
