// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::drum::sound::{HitKernel, KitBill, PartBill};
use crate::dsp::drum::types::{ChokeGroup, DrumHit, KernelBill};
use crate::dsp::drum::view::KIT_VIEW;
use crate::dsp::tape_engine::params::Retrig;
use core::cmp::Reverse;

#[cfg(feature = "tape")]
use super::Streaming;
use super::{AudioShared, Instrument, Plays, SYMPATHETIC, Waiting, part_sound, shares_of};
use crate::MidiNote;
use crate::dsp::engines::SlotKind;
use crate::dsp::knobs::Gliding;
use crate::dsp::voice::{HighNote, Voice};
use crate::hw::{Cost, MAX_PARTS, MAX_VOICES};
use crate::params::EngineType;
use crate::project::PartId;
use crate::voice_alloc::{Steal, VoiceIdx};

impl Instrument {
    /// A patch edit changes its voices' cost; fade voices out if that went
    /// over the budget (ADR 0027). The slot stays taken until the fade ends
    /// and `render` step 5 frees it. Once a block: a later note-on, or the
    /// render, on the same snapshot reuses it (ADR 0091), so a burst of
    /// notes, admitted or refused, costs the Parts once.
    #[optimize(size)]
    pub(super) fn recost(&mut self, shared: &AudioShared) {
        // SMART EQ's bands starting or coming to rest move the Parts'
        // bills with the same snapshot.
        let smart_load = self.smart_load(shared);
        let at = core::ptr::from_ref(shared) as usize;
        // What the bills last carried is kept with the EQ's state (ITCM):
        // D2, where the Instrument lives, has no byte to spare.
        if self.costed == at && self.eq.get().billed == smart_load {
            return;
        }
        self.eq.get().billed = smart_load;
        #[cfg(feature = "probe")]
        let t0 = crate::probe::now();
        // Each kit's bill read once: the Part's bill, its glide and its
        // hits' all from the same kit, with each ringing hit's struck
        // sound, whose filter it runs whatever the kit says now (private #977).
        let kits = self.ringing_kits();
        // Each voice's passing extra, a hit's live follow or a MODAL
        // restart (`AdmitDoor::passing`, bank 2's); none with the door closed.
        let passing =
            Self::admission(|d| d.passing(self, shared)).unwrap_or([Cost::ZERO; MAX_VOICES]);
        // Only a Part with a gliding knob pays the glide scans (ADR 0117).
        let glides: [Cost; MAX_PARTS] = core::array::from_fn(|p| {
            let g = self.knobs[p].0.gliding();
            if g == Gliding::default() {
                return Cost::ZERO;
            }
            let part = &shared.parts[p];
            if part.params.engine() == EngineType::Drum {
                return Voice::drum_glide_extra(&part.params, &part.mod_state, g, kits[p]);
            }
            Voice::glide_extra(&part.params, &part.mod_state, g)
        });
        let costs: [PartBill; MAX_PARTS] =
            core::array::from_fn(|p| shared.parts[p].voice_cost(kits[p]));
        // Which Parts ramp ALGO's pitch, and its bill, once a publish
        // (private #164, `part_sound::ramps_in`, bank 2's).
        let ramps = Self::part_door(|d| d.ramps(shared)).unwrap_or(part_sound::Ramps::NONE);
        self.ramps = ramps.parts;
        // A new note is judged with its Part's glide on it (ADR 0117).
        self.costs = core::array::from_fn(|p| costs[p].with(glides[p] + ramps.bills[p]));
        (self.costed, self.costings) = (at, self.costings.wrapping_add(1));
        // The Parts' MAX VOICES and RESERVE for this snapshot's picks (ADR 0281).
        self.alloc.set_shares(shares_of(shared));
        #[cfg(feature = "probe")]
        crate::probe::acc(8, crate::probe::now().wrapping_sub(t0));
        // A sounding Part's knobs, EQ and RES bank, `reserved`'s (ADR 0112,
        // 0343); its formant reach on its first voice (ADR 0131).
        self.bill_parts(shared, smart_load);
        let mut knobs = [false; MAX_PARTS];
        let mut reach: [Option<HighNote>; MAX_PARTS] = [None; MAX_PARTS];
        for vi in VoiceIdx::ALL {
            let v = vi.index();
            if let Some(q) = self.alloc.slot(vi).part() {
                let p = q.index();
                let part = &shared.parts[p];
                let first = !core::mem::replace(&mut knobs[p], true);
                if first {
                    reach[p] = HighNote::of(
                        &part.params,
                        &part.mod_state,
                        shared.mpe.reach(&part.mix),
                        shared.tune,
                    );
                }
                let high = match (self.alloc.slot(vi).note(), reach[p]) {
                    (Some(n), Some(h)) => h.tuned(crate::tuning::offset(p, n.get())).bill(
                        n,
                        self.voices[v].algo_slide(),
                        first,
                    ),
                    _ => Cost::ZERO,
                };
                // A voice still fading out on another Part plays that Part's
                // engine, billed as its fade (`fade_from`): no held extra
                // of this Part's reads it.
                let waits = self.sounding[v] != Some(q) && self.voices[v].is_active();
                let voice = &self.voices[v];
                let held = if waits {
                    Cost::ZERO
                } else {
                    voice.held_model_extra(&part.params)
                        + voice.held_level_extra(&part.params, &part.mod_state)
                        + voice.held_ops_extra(&part.params, &part.mod_state)
                } + self.streaming[v].looped
                    + high;
                // A hit bills its own kernel, not its kit's costliest; a
                // flat bill (not DRUM) has no kernel, so `Ended` is whole.
                let bill = costs[p];
                let own = match part.params.engine() {
                    EngineType::Drum => bill.hit(match self.bill_of(vi, q) {
                        Some(b) => HitKernel::Sounding(b),
                        None => HitKernel::Ended,
                    }),
                    // A PRISM note bills its sounding tones; one waiting
                    // to start, every tone that is on.
                    EngineType::Prism => match self.prism_tones(vi, q) {
                        Some(tones) => bill.hit(HitKernel::Ended) + tones,
                        None => bill.whole(),
                    },
                    EngineType::Algo | EngineType::Modal | EngineType::Tape | EngineType::Va => {
                        bill.hit(HitKernel::Ended)
                    }
                };
                // A hit's live follow (private #962) or a MODAL restart (ADR
                // 0400), as a knob's glide: admission's.
                self.alloc
                    .recost_with_glide(vi, own + held, glides[p] + passing[v]);
            }
        }
        // Only the bus as billed, the knobs' reads, the LFO clocks and the
        // Parts' terms: ORBIT's reserve refuses new voices, it never fades
        // out sounding ones (ADR 0091).
        // A shed voice stays booked till it frees: the Parts, so this, hold.
        let fixed = self.fixed_reserve();
        while let Some(v) = self.alloc.shed(fixed) {
            self.shed(v);
        }
    }

    /// What this block may still clear (`AdmitDoor::clear_avail`, bank
    /// 2's, ADR 0311); what `clear_left` keeps with the door closed.
    pub(super) fn clear_avail(&self) -> usize {
        Self::admission(|d| d.clear_avail(self)).unwrap_or(self.clear_left)
    }

    /// Each Part's kit bill with each ringing hit's runs folded in
    /// (`AdmitDoor::ringing_kits`, bank 2's, private #977); the kits as published
    /// with the door closed.
    fn ringing_kits(&self) -> [KitBill; MAX_PARTS] {
        Self::admission(|d| d.ringing_kits(self))
            .unwrap_or_else(|| PartId::ALL.map(|p| KIT_VIEW.bill(p)))
    }

    /// A new formant note's reach on Part `p` (`HighNote::bill`, the
    /// Part's term on its `first` voice), its spans past C8 judged at a
    /// glide steal's start too: any of the Part's sounding voices may be
    /// taken, so its highest note and largest slide.
    #[inline(never)]
    pub(super) fn high_note(&self, q: PartId, shared: &AudioShared, note: MidiNote) -> Cost {
        let part = &shared.parts[q.index()];
        let first = !self.alloc.booked_parts().contains(q);
        let (mut top, mut slide) = (note.get(), 1.0f32);
        if part.params.pitch.steal_glide().is_some() {
            for vi in VoiceIdx::ALL {
                let v = vi.index();
                let s = *self.alloc.slot(vi);
                if s.part() == Some(q) {
                    top = top.max(s.note().map_or(0, MidiNote::get));
                    slide = slide.max(self.voices[v].algo_slide());
                }
            }
        }
        HighNote::of(
            &part.params,
            &part.mod_state,
            shared.mpe.reach(&part.mix),
            shared.tune,
        )
        .map_or(Cost::ZERO, |h| {
            // The sharper in the Part's table of the two keys it may play.
            let part = q.index();
            let up = crate::tuning::offset(part, top).max(crate::tuning::offset(part, note.get()));
            h.tuned(up)
                .bill(MidiNote::new(top).unwrap_or(note), slide, first)
        })
    }

    /// Voice `v` stolen as a card steal stops it (`kill`, `shed`): it
    /// fades out, still billed. For the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn steal_for_test(&mut self, v: usize) {
        let vi = VoiceIdx::ALL[v];
        self.alloc.kill(vi);
        self.shed(vi);
    }

    /// The load net (ADR 0273): a block ran past `BlockBudget::shed_at`,
    /// so one voice fades out before the next, the one a budget shed takes
    /// among those sounding and not yet fading (a silent or fading one
    /// frees nothing), whatever the bills say. `false` when none is left.
    pub fn shed_for_load(&mut self) -> bool {
        let voices = &self.voices;
        let sounds = |v: VoiceIdx| {
            let v = &voices[v.index()];
            v.is_active() && !v.fading()
        };
        let Some(v) = self.alloc.shed_one(sounds) else {
            return false;
        };
        self.shed(v);
        true
    }

    /// Render's step 5 for voice `vi`: quiet and with no note waiting, it is
    /// freed as released or shed (`release_finished`), and rests.
    pub(super) fn free_if_quiet(&mut self, vi: VoiceIdx) {
        let v = vi.index();
        if !self.voices[v].is_active()
            && (self.waiting[v].is_none() || self.alloc.slot(vi).note().is_none())
        {
            self.waiting[v] = None;
            self.alloc.release_finished(vi);
            #[cfg(feature = "tape")]
            if self.alloc.slot(vi).is_free() {
                self.streaming[v] = Streaming::IDLE;
            }
            self.voices[v].rest(&mut self.sym);
        }
    }

    /// Voice `v`, marked dying, fades out: a note waiting for it is dropped
    /// unheard (ADR 0027). Any slot promised or bound to it goes when it
    /// rests, freed.
    #[optimize(size)]
    pub(super) fn shed(&mut self, v: VoiceIdx) {
        let queued = self.voices[v.index()].kill();
        if self.waiting[v.index()].take().is_some() || queued {
            self.alloc.dropped_unheard();
        }
    }

    /// `key`'s hit on DRUM Part `id`, after ending through the fade, as a
    /// shed does, what it chokes (ADR 0265): its own pad's voices if it
    /// CUTs, and every other pad's in its choke group but OFF. A hit still
    /// waiting out a fade counts as its pad's in the kit now, and is
    /// dropped unheard. With it, what a hit that needs room may steal: a
    /// pad's live voices left, a STACK pad's own (ADR 0280), else any. Out of
    /// line: bank 1's (ADR 0251). `None` on a NONE pad, which chokes
    /// nothing (ADR 0318).
    #[inline(never)]
    pub(super) fn choke(&mut self, id: PartId, key: MidiNote) -> Option<(DrumHit, Steal)> {
        let hit = KIT_VIEW.hit(id, key)?;
        let (pad, p) = (hit.pad(), hit.params());
        let mut own = Steal::Any;
        for wi in VoiceIdx::ALL {
            let s = *self.alloc.slot(wi);
            if s.part() != Some(id) || s.dying() {
                continue;
            }
            let Some(h) = self.hit_of(wi, id) else {
                continue;
            };
            let ends = if h.pad() == pad {
                p.retrig() == Retrig::Cut
            } else {
                p.choke() != ChokeGroup::Off && h.params().choke() == p.choke()
            };
            if ends {
                self.alloc.kill(wi);
                self.shed(wi);
            } else if h.pad() == pad {
                own = own.mine(wi);
            }
        }
        Some((hit, own))
    }

    /// What PRISM voice `wi`'s sounding tones bill, if it plays Part `id`'s
    /// note and none waits to start on it.
    fn prism_tones(&self, wi: VoiceIdx, id: PartId) -> Option<Cost> {
        let slot = wi.index();
        let playing = self.sounding.get(slot) == Some(&Some(id))
            && self.waiting.get(slot).is_some_and(Option::is_none);
        self.voices
            .get(slot)
            .and_then(Voice::prism_cost)
            .filter(|_| playing)
    }

    /// `hit_of`'s bill for its next block (ADR 0287): a waiting hit's at
    /// its strike, a sounding one's by its kernel's pace.
    fn bill_of(&self, wi: VoiceIdx, id: PartId) -> Option<KernelBill> {
        let w = wi.index();
        match self.waiting[w] {
            Some(Waiting {
                plays: Plays::Hit, ..
            }) => self
                .alloc
                .slot(wi)
                .note()
                .and_then(|n| KIT_VIEW.hit(id, n))
                .map(|h| h.bill(self.sample_rate)),
            Some(Waiting {
                plays: Plays::Note | Plays::Strike,
                ..
            }) => None,
            None => self.voices[w]
                .drum_bill()
                .filter(|_| self.sounding[w] == Some(id)),
        }
    }

    /// The hit voice `w`, booked by DRUM Part `id`, plays: the one
    /// waiting out its fade as its pad's in the kit now, else the one
    /// sounding. Out of line: `choke` and the bills share one copy.
    #[inline(never)]
    fn hit_of(&self, wi: VoiceIdx, id: PartId) -> Option<DrumHit> {
        let w = wi.index();
        match self.waiting[w] {
            Some(Waiting {
                plays: Plays::Hit, ..
            }) => self.alloc.slot(wi).note().and_then(|n| KIT_VIEW.hit(id, n)),
            Some(_) => None,
            None => self.voices[w]
                .drum_hit()
                .filter(|_| self.sounding[w] == Some(id)),
        }
    }

    /// Every sounding voice of Part `q` fades out, as a shed one does:
    /// RETRIG CUT.
    pub(super) fn cut_part(&mut self, q: PartId) {
        for wi in VoiceIdx::ALL {
            let s = *self.alloc.slot(wi);
            if s.part() == Some(q) && !s.dying() && !s.is_free() {
                self.alloc.kill(wi);
                self.shed(wi);
            }
        }
    }

    /// A Part whose Sound has just become Sympathetic: its held, sounding
    /// notes restart on it, each fading first and waiting as another
    /// Part's steal does, so each restart's clear goes through the budget.
    /// Newest first, they are promised the free slots, so the last four
    /// played ring and the rest play bare (rule of 2026-09-29,
    /// spec § 4.5). Nothing is evicted.
    pub(super) fn restart_switched(&mut self, shared: &AudioShared) {
        for (q, part) in PartId::ALL.into_iter().zip(&shared.parts) {
            let p = q.index();
            let kind = SlotKind::of(&part.params);
            let became = kind == SYMPATHETIC && self.last_kind[p] != SYMPATHETIC;
            self.last_kind[p] = kind;
            if !became {
                continue;
            }
            // A note already Sympathetic (a note-on since the switch) keeps
            // what it has, unless it fades toward its own restart (MODE
            // flipped away and back within the fade); a shed note stays
            // shed.
            let mut held = [(VoiceIdx::ALL[0], 0u32); MAX_VOICES];
            let mut n = 0;
            for vi in VoiceIdx::ALL {
                let (s, voice) = (self.alloc.slot(vi), &self.voices[vi.index()]);
                if s.held()
                    && !s.dying()
                    && s.part() == Some(q)
                    && self.sounding[vi.index()] == Some(q)
                    && voice.is_active()
                    && (voice.kind() != SYMPATHETIC || voice.restarts())
                {
                    held[n] = (vi, s.age());
                    n += 1;
                }
            }
            let held = &mut held[..n];
            held.sort_unstable_by_key(|&(_, age)| Reverse(age));
            for &(id, _) in held.iter() {
                let v = id.index();
                self.sym.alloc_mut().place(id);
                // Its note waits for the fade; a note that came mid-fade
                // gives way to it.
                let vel = self.voices[v].velocity();
                self.waiting[v].get_or_insert(Waiting {
                    vel,
                    source: None,
                    plays: Plays::Note,
                });
                let _ = self.voices[v].kill();
            }
        }
    }
}
