// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::drum::sound::HitKernel;
use crate::dsp::drum::types::DrumHit;
use crate::dsp::drum::view::KIT_VIEW;

#[cfg(feature = "tape")]
use super::Streaming;
use super::{AudioShared, HeldKeys, Instrument, NoteOrigin, Plays, SYMPATHETIC, Waiting};
use crate::dsp::engines::{EngineCtx, SlotKind};
use crate::dsp::voice::Own;
use crate::hw::{Cost, MAX_VOICES};
use crate::note_queue::{NoteEvent, NoteKind};
use crate::params::{EngineType, ParamSnapshot};
use crate::project::PartId;
use crate::source_table::GateView;
use crate::stream::port::{CtxBase, VoicePorts};
use crate::voice_alloc::VoiceIdx;
use crate::{MidiChannel, MidiNote, Velocity};

impl Instrument {
    /// Starts the waiting notes on idle voices oldest first, by `Allocator`
    /// age, while the clear budget takes them: the first that doesn't fit
    /// queues the rest (`admit`).
    pub(super) fn start_waiting<P: VoicePorts>(
        &mut self,
        shared: &AudioShared,
        src: &GateView<'_>,
        ports: &mut P,
    ) {
        let mut queue = [(u32::MAX, VoiceIdx::ALL[0]); MAX_VOICES];
        let mut n = 0;
        for vi in VoiceIdx::ALL {
            let v = vi.index();
            let strike = self.waiting[v].is_some_and(|w| w.plays == Plays::Strike);
            if strike || (!self.voices[v].is_active() && self.waiting[v].is_some()) {
                queue[n] = (self.alloc.slot(vi).age(), vi);
                n += 1;
            }
        }
        queue[..n].sort_unstable();
        for &(_, vi) in &queue[..n] {
            let v = vi.index();
            let s = *self.alloc.slot(vi);
            if let (Some(w), Some(q), Some(note)) = (self.waiting[v], s.part(), s.note())
                && self.start(vi, (w, q, note, s.held()), shared, src, ports)
            {
                self.waiting[v] = None;
            }
        }
    }

    /// Starts idle voice `v`'s waiting note `w` on Part `q`,
    /// released at once unless `held`, if the block's clear budget lets it:
    /// false if it must wait on. A Sympathetic note is placed as it starts
    /// (its Part may have become Sympathetic while it waited): it keeps its
    /// promise, takes a free slot, or plays bare. A hit whose Part left
    /// DRUM, or a note whose Part became DRUM, is dropped unheard: its
    /// slot dies, freed on the next block.
    fn start<P: VoicePorts>(
        &mut self,
        vi: VoiceIdx,
        (w, q, note, held): (Waiting, PartId, MidiNote, bool),
        shared: &AudioShared,
        src: &GateView<'_>,
        ports: &mut P,
    ) -> bool {
        let v = vi.index();
        let params = &shared.parts[q.index()].params;
        let hit = w.plays == Plays::Hit;
        if hit != (params.engine() == EngineType::Drum) {
            self.alloc.kill(vi);
            self.alloc.dropped_unheard();
            return true;
        }
        if SlotKind::of(params) == SYMPATHETIC {
            self.sym.alloc_mut().place(vi);
        }
        // A pending strike on its sounding voice (ADR 0311) is judged in
        // bank 2 (`AdmitDoor::strike_ready`): one that can't start fades
        // out and waits as a note. Closed, it takes `admit`'s one worst
        // note-on a block, and waits on it as the note it then is.
        let strike = w.plays == Plays::Strike;
        let ready = if strike {
            Self::admission(|d| d.strike_ready(self, vi, params, note, w))
                .unwrap_or_else(|| self.admit(vi, params, note))
        } else {
            self.admit(vi, params, note)
        };
        if !ready {
            return false;
        }
        self.alloc.fade_from(vi, Cost::ZERO);
        #[cfg(feature = "tape")]
        {
            self.streaming[v].fading = None;
        }
        let port = self.port_of(v);
        // A strike in place keeps the tuning its note-on set.
        let to = if strike {
            self.tuned.now(v)
        } else {
            self.tuned
                .strike(v, crate::tuning::offset(q.index(), note.get()))
        };
        self.sounding[v] = Some(q);
        if hit {
            if !self.start_hit(vi, w.vel, params, src) {
                self.alloc.kill(vi);
                self.alloc.dropped_unheard();
            }
            return true;
        }
        let voice = &mut self.voices[v];
        let base = CtxBase {
            sym: &mut self.sym,
            src,
            part: q,
            tune: self.tune + to,
        };
        ports.ctx(base, vi, port, |ctx| {
            let _ = voice.note_on(note, w.vel, params, w.source, ctx);
            if !held {
                voice.note_off(ctx);
            }
        });
        true
    }

    /// A waiting hit on DRUM, `start`'s: its pad's, from the kit as it is
    /// now; none if the pad is NONE now (ADR 0318). Whether it started.
    #[inline(never)]
    fn start_hit(
        &mut self,
        v: VoiceIdx,
        vel: Velocity,
        params: &ParamSnapshot,
        src: &GateView<'_>,
    ) -> bool {
        let s = *self.alloc.slot(v);
        let (Some(id), Some(key)) = (s.part(), s.note()) else {
            return false;
        };
        let Some(hit) = KIT_VIEW.hit(id, key) else {
            return false;
        };
        self.strike(v, id, (&hit, vel, key, s.held()), params, (src, 0.0))
    }

    /// Every DRUM Part on `heard` (MPE's master for a live member
    /// channel) strikes `ev`'s pad (ADR 0265): `handle_streamed`'s note-on
    /// for a kit, outside every port's instantiation (ORBIT's is bank 2's,
    /// ADR 0251), as a hit never streams. The key is never snapped. The
    /// hit's CUT and chokes go first (`choke`); it takes a voice without
    /// re-striking its key's, so STACK keeps the old one; a voice still
    /// sounding, whoever's, is waited out (`waiting`), never queued inside
    /// it.
    #[inline(never)]
    pub(super) fn drum_on(
        &mut self,
        ev: NoteEvent,
        heard: MidiChannel,
        shared: &AudioShared,
        from: NoteOrigin,
        src: &GateView<'_>,
    ) {
        let NoteKind::On(vel) = ev.kind else {
            return;
        };
        for (q, part) in PartId::ALL.into_iter().zip(&shared.parts) {
            let p = q.index();
            if part.mix.channel != heard || part.params.engine() != EngineType::Drum {
                continue;
            }
            let key = ev.note;
            // The KIT page's pad follows the player's hits, a NONE pad's
            // too (ADR 0318).
            if from == NoteOrigin::Live {
                KIT_VIEW.struck(q, KIT_VIEW.pad(q, key));
            }
            // A NONE pad: nothing struck, choked, booked or refused.
            let Some((hit, mine)) = self.choke(q, key) else {
                continue;
            };
            // The bill `recost` worked out, so the kit it read.
            let cost = self.costs[p].hit(HitKernel::Sounding(hit.bill(self.sample_rate)));
            let reserved = self.reserved() + self.entry_terms(q);
            let mode = part.mix.mode();
            let high_first = Self::admission(|d| d.streams(shared, src)).unwrap_or(false);
            let Some(vi) = self
                .alloc
                .pick_hit_at(q, mode, key, (cost, reserved), (mine, high_first))
                .filter(|&voice| self.fade_fits(voice, q, (cost, reserved)))
            else {
                self.alloc.refuse();
                continue;
            };
            let v = vi.index();
            let was = *self.alloc.slot(vi);
            self.held_keys[v] = HeldKeys::EMPTY.with(key);
            self.alloc.book_hit(vi, q, mode, key, cost);
            let waits = self.voices[v].is_active();
            if waits && !was.dying() {
                self.alloc.fade_from(vi, was.cost());
            }
            let waited = self.waiting[v].take().is_some();
            let queued = if waits {
                self.waiting[v] = Some(Waiting {
                    vel,
                    source: None,
                    plays: Plays::Hit,
                });
                self.voices[v].kill()
            } else {
                self.sounding[v] = Some(q);
                !self.strike(vi, q, (&hit, vel, key, true), &part.params, (src, 0.0))
            };
            #[cfg(feature = "tape")]
            {
                let old = self.streaming[v].billed();
                self.streaming[v] = Streaming {
                    fading: old.filter(|_| self.voices[v].fading()),
                    ..Streaming::IDLE
                };
            }
            if waited || queued {
                self.alloc.dropped_unheard();
            }
            self.note_channel[v] = ev.channel;
            self.note_origin[v] = from;
            self.keys[v] = key;
            self.poly[v] = 0;
            self.master[v] = heard;
            // A hit plays no MPE expression of its own.
            self.voices[v].ease_own(Own::default(), None);
            self.sustained[v] = false;
            self.resnap_to[v] = None;
        }
    }

    /// `hit` from `key` at `vel` on idle voice `v` of Part `q`, released at
    /// once unless `held`; `to` the key's tuning offset, which DRUM ignores.
    /// No port: a hit never streams. Out of line and not generic, so no
    /// port's instantiation (ORBIT's is bank 2's) carries it: bank 1's
    /// (ADR 0251). Whether it started.
    #[inline(never)]
    fn strike(
        &mut self,
        v: VoiceIdx,
        id: PartId,
        (hit, vel, key, held): (&DrumHit, Velocity, MidiNote, bool),
        params: &ParamSnapshot,
        (src, to): (&GateView<'_>, f32),
    ) -> bool {
        let seed = KIT_VIEW.next_seed(id);
        // VARIETY's draw (ADR 0372), bank 2's; at 0 or closed, as set.
        let varied = if hit.variety().is_none() {
            None
        } else {
            Self::admission(|d| d.vary(hit, seed, self.sample_rate)).flatten()
        };
        let ctx = &mut EngineCtx {
            sym: &mut self.sym,
            src,
            streams: None,
            part: id,
            tune: self.tune + to,
        };
        let voice = &mut self.voices[v.index()];
        let started = voice.strike(key, (hit, seed, varied.as_ref()), vel, params, ctx);
        if !held {
            voice.note_off(ctx);
        }
        started
    }

    /// Whether voice `v` may start `note` on `params` this block: anything
    /// but Sympathetic may; Sympathetic if no note waits on the clear
    /// budget before it and its clear fits what the block has left, which
    /// it then takes. One that doesn't fit starts the queue.
    fn admit(&mut self, vi: VoiceIdx, params: &ParamSnapshot, note: MidiNote) -> bool {
        if SlotKind::of(params) != SYMPATHETIC {
            return true;
        }
        // Bank 2's (`AdmitDoor::admit_sym`); closed, one worst note-on a
        // block (`clear_left`), as before private #306.
        match Self::admission(|d| d.admit_sym(self, vi, params, note)) {
            Some(ok) => ok,
            None => {
                let bytes = self.voices[vi.index()].sym_note_on_clear(&self.sym, note, params);
                if self.clear_backlog || bytes > self.clear_left {
                    self.clear_backlog = true;
                    return false;
                }
                self.clear_left -= bytes;
                true
            }
        }
    }
}
