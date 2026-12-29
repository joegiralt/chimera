// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{AfterFade, Voice};
use crate::dsp::algo::engine::AlgoLive;
use crate::dsp::drum::engine::MidSide;
use crate::dsp::drum::types::{DrumHit, HitSeed, KernelBill, SampleRate, VariedHit};
use crate::dsp::drum::view::KIT_VIEW;
use crate::dsp::engines::{EngineCtx, EngineSlot, SlotKind};
use crate::dsp::envelope::Envelope;
use crate::dsp::gate::AmpGate;
use crate::dsp::lpg::Onset;
use crate::dsp::modal::{ResonatorMode, SymPool};
use crate::hw::Cost;
use crate::modulation::{MAX_MOD_SOURCES, ModState};
use crate::params::{EngineType, ParamSnapshot, Steal};
use crate::project::SourceId;
use crate::{MidiNote, Velocity};

impl Voice {
    /// The bytes a Sympathetic note-on of `note` on `params` here clears:
    /// pure, for the `Instrument`'s per-block clear budget (spec § 4.8).
    /// One that starts now on its sounding engine clears nothing: a
    /// re-strike adds to it, and a glide steal writes only its rings'
    /// growth.
    pub fn sym_note_on_clear(
        &self,
        pool: &SymPool,
        note: MidiNote,
        params: &ParamSnapshot,
    ) -> usize {
        let adds = self.starts_now(params, pool) && params.pitch.steal == Steal::Glide;
        self.slot
            .sym_note_on_clear(pool, self.id, (note, adds, self.sample_rate))
    }

    /// What a Sympathetic note-on of `note` here writes when its strike
    /// adds to the sounding engine (`ModalEngine::strike_clear`): a
    /// re-strike's none, STEAL GLIDE's growth; `None` when it starts
    /// fresh, a CUT among them.
    /// Inlined into its one caller, bank 2's (ADR 0320).
    #[inline(always)]
    pub fn sym_strike_adds(
        &self,
        pool: &SymPool,
        note: MidiNote,
        params: &ParamSnapshot,
    ) -> Option<usize> {
        let glide = self.starts_now(params, pool) && params.pitch.steal == Steal::Glide;
        match &self.slot {
            EngineSlot::Modal(m) => m.strike_clear(note.get(), glide, self.sample_rate, pool),
            _ => None,
        }
    }

    /// Up to `max` bytes of a waiting Sympathetic note's clear done ahead
    /// (`SymPool::pre_clear`): its lines only while the voice is idle, the
    /// set it will ring at any time. What it cleared.
    /// Inlined into its one caller, bank 2's (ADR 0320).
    #[inline(always)]
    pub fn sym_pre_clear(&mut self, pool: &mut SymPool, max: usize) -> usize {
        let engine = match &mut self.slot {
            EngineSlot::Modal(m) if !self.active => Some(&mut **m),
            _ => None,
        };
        pool.pre_clear(engine, self.id, max)
    }

    /// On a fading voice, or one sounding another engine or model, the note
    /// waits for the fade-out and then starts clean. Returns whether it replaced
    /// a note still waiting, unheard. A TAPE note plays `source`. Out of
    /// line: one copy for every port's note-on (ORBIT's is bank 2's).
    #[inline(never)]
    pub fn note_on(
        &mut self,
        note: MidiNote,
        velocity: Velocity,
        params: &ParamSnapshot,
        source: Option<SourceId>,
        ctx: &mut EngineCtx<'_>,
    ) -> bool {
        let replaced = self.after_fade == AfterFade::Note;
        self.held = true;
        if self.fade > 0 || (self.active && self.stale(params, ctx.sym)) {
            self.last_note = note;
            self.last_velocity = velocity;
            self.last_source = source;
            self.after_fade = AfterFade::Note;
            self.fade_out();
            return replaced;
        }
        self.trigger(note, velocity, params, source, None, ctx);
        replaced
    }

    /// `hit` at `velocity` on a voice at rest, from `key`, its noise seeded
    /// `seed`, as its VARIETY drew it if it did (ADR 0372). Never on a voice sounding or fading, nor on a Sound other
    /// than DRUM: the `Instrument` waits a voice's fade out itself (its
    /// `waiting`), so no hit is ever queued inside a voice to replay into
    /// a slot of another engine. Returns whether it started.
    pub fn strike(
        &mut self,
        key: MidiNote,
        (hit, seed, varied): (&DrumHit, HitSeed, Option<&VariedHit>),
        velocity: Velocity,
        params: &ParamSnapshot,
        ctx: &mut EngineCtx<'_>,
    ) -> bool {
        if self.fade > 0 || self.active || params.engine() != EngineType::Drum {
            return false;
        }
        self.held = true;
        self.trigger(key, velocity, params, None, Some((hit, seed, varied)), ctx);
        true
    }

    /// The PAN of the hit its DRUM slot sounds, off centre.
    pub fn drum_pan(&self) -> Option<MidSide> {
        match &self.slot {
            EngineSlot::Drum(d) if self.active => d.pan(),
            _ => None,
        }
    }

    /// The hit its DRUM slot sounds, if it does.
    pub fn drum_hit(&self) -> Option<DrumHit> {
        match &self.slot {
            EngineSlot::Drum(d) if self.active => d.hit(),
            _ => None,
        }
    }

    /// What the hit its DRUM slot sounds runs, for its Part's kit bill
    /// (`DrumEngine::runs`, private #977).
    /// Inlined into its one caller, bank 2's (ADR 0320).
    #[inline(always)]
    pub fn drum_runs(&self) -> Option<crate::dsp::drum::sound::Runs> {
        match &self.slot {
            EngineSlot::Drum(d) if self.active => d.runs(),
            _ => None,
        }
    }

    /// What its DRUM hit's live follow adds its next block, its Part's
    /// kit at `seq` (`DrumEngine::follow_state`, private #962); 0 for any other
    /// slot.
    /// Inlined into its one caller, bank 2's (ADR 0320).
    #[inline(always)]
    pub fn drum_follow_extra(&self, seq: crate::dsp::drum::view::KitSeq) -> Cost {
        match &self.slot {
            EngineSlot::Drum(d) if self.active => d.follow_state(seq).cost(),
            _ => Cost::ZERO,
        }
    }

    /// `drum_hit`'s bill for its next block (`DrumEngine::bill`).
    pub fn drum_bill(&self) -> Option<KernelBill> {
        match &self.slot {
            EngineSlot::Drum(d) => d.bill().filter(|_| self.active),
            EngineSlot::Algo(_)
            | EngineSlot::Modal(_)
            | EngineSlot::Tape(_)
            | EngineSlot::Va(_)
            | EngineSlot::Prism(_) => None,
        }
    }

    /// A PRISM voice's sounding tones.
    pub fn sounding_tones(&self) -> Option<u8> {
        match &self.slot {
            EngineSlot::Prism(prism) => Some(prism.sounding_tones()),
            EngineSlot::Algo(_)
            | EngineSlot::Modal(_)
            | EngineSlot::Tape(_)
            | EngineSlot::Va(_)
            | EngineSlot::Drum(_) => None,
        }
    }

    /// What a PRISM voice's tones bill now (`PrismEngine::cost`).
    pub fn prism_cost(&self) -> Option<Cost> {
        match &self.slot {
            EngineSlot::Prism(prism) => Some(prism.cost()),
            EngineSlot::Algo(_)
            | EngineSlot::Modal(_)
            | EngineSlot::Tape(_)
            | EngineSlot::Va(_)
            | EngineSlot::Drum(_) => None,
        }
    }

    fn trigger(
        &mut self,
        note: MidiNote,
        velocity: Velocity,
        params: &ParamSnapshot,
        source: Option<SourceId>,
        hit: Option<(&DrumHit, HitSeed, Option<&VariedHit>)>,
        ctx: &mut EngineCtx<'_>,
    ) {
        let pool = &mut *ctx.sym;
        // Another engine or model starts clean, in place; so does a bare
        // Sympathetic slot whose new note has a set. A Sympathetic note
        // rings the set promised to its voice (the `Instrument` places each
        // as it starts), or plays bare.
        let kind = SlotKind::of(params);
        if self.stale(params, pool) {
            self.rebuild(kind, pool);
        }
        if kind != SlotKind::Modal(ResonatorMode::Sympathetic) {
            // A promise made for a note since replaced doesn't outlive it.
            pool.alloc_mut().cancel(self.id);
        }
        // The gate's strike (ADR 0195): a voice at rest starts it shut.
        self.lpg.strike(if self.active {
            Onset::Again
        } else {
            Onset::Fresh
        });
        if !self.active {
            // A fresh note: no ramp from the last note's settings, and no
            // ring left in the filter.
            self.filter.reset();
            self.stab.hold();
            self.fb_last = params.filter.fb;
            self.fx.hold();
            self.dc.reset();
            self.gate = AmpGate::OPEN;
            self.volume.hold();
            self.last = None;
            self.slot.hold();
            // An idle voice's ENV slots and last source values start as a
            // fresh voice's. Idle is silent: a release its VCA routes still
            // hold keeps the voice active (`vca_holds`).
            self.envs = [Envelope::new(); 3];
            self.mod_values = [0.0; MAX_MOD_SOURCES];
            self.press = 0.0;
            self.tap_amt = [[0; 4]; 2];
            self.vca_velocity = velocity;
        }
        self.retrigger = true;
        self.gate.restart();
        self.stab
            .note_on(ctx.part, self.id.index() as u32, note.get());
        self.last_note = note;
        self.last_velocity = velocity;
        self.last_source = source;
        #[cfg(feature = "probe")]
        let t0 = crate::probe::now();
        self.slot
            .note_on(note, velocity, params, self.sample_rate, source, ctx);
        if let (Some((hit, seed, varied)), EngineSlot::Drum(d)) = (hit, &mut self.slot) {
            let sr = SampleRate::new(self.sample_rate).unwrap_or(SampleRate::HW);
            d.strike(hit, velocity, (seed, varied), sr);
            d.watch(KIT_VIEW.seq(ctx.part));
        }
        #[cfg(feature = "probe")]
        let t1 = crate::probe::now();
        #[cfg(feature = "probe")]
        crate::probe::acc(4, t1.wrapping_sub(t0));
        for e in &mut self.envs {
            e.note_on();
        }
        for (l, p) in self.lfos.iter_mut().zip(&params.lfos) {
            l.note_on(p);
        }
        self.active = true;
        // Until the first block renders, a fade has these to keep.
        self.played.clone_from(params);
        if let EngineSlot::Drum(d) = &self.slot {
            d.overlay(&mut self.played);
        }
        self.played_live = AlgoLive::from_params(params.algo());
        #[cfg(feature = "probe")]
        crate::probe::acc(7, crate::probe::now().wrapping_sub(t1));
    }

    /// The note moves to `note` without a strike, gliding there on the
    /// voice's pitch path (ADR 0042, as a glide steal does, ADR 0065): a
    /// one-pole in log pitch, `glide_samples` 95 % of the way (the time
    /// constant a third of it). The envelopes and the modulators run on;
    /// NOTE reads the new note. A fading voice moves only the note that
    /// starts after its fade; an idle one has nothing to move. Its cost:
    /// three transcendentals (the start ratio, `Glide::new`), and on Modal
    /// the rings' growth (`retune_clear`), which the caller bills.
    pub fn retune(&mut self, note: MidiNote, glide_samples: u32, ctx: &mut EngineCtx<'_>) {
        if self.fade > 0 {
            if self.after_fade != AfterFade::Idle {
                self.last_note = note;
            }
            return;
        }
        if !self.active {
            return;
        }
        self.last_note = note;
        self.stab.retune(note.get());
        let tau = glide_samples as f32 / (3.0 * self.sample_rate as f32);
        self.slot.retune(note, (self.sample_rate, tau), ctx);
    }

    /// The bytes `retune` to `note` writes to the lines (`ModalEngine::fit`'s
    /// growth), for the `Instrument`'s clear budget: none fading or idle.
    pub fn retune_clear(&self, pool: &SymPool, note: MidiNote) -> usize {
        if self.fade > 0 || !self.active {
            return 0;
        }
        self.slot.retune_clear(pool, note, self.sample_rate)
    }

    /// What a voice playing `p` under `mods` costs more while it may
    /// retune (`EngineSlot::glide_cost`).
    pub fn glide_cost(p: &ParamSnapshot, mods: &ModState) -> Cost {
        EngineSlot::glide_cost(p, mods)
    }

    pub fn note_off(&mut self, ctx: &mut EngineCtx<'_>) {
        // ONESHOT ignores note-off (CHOMPI's sustain off): the gate stays
        // and the note ends at its END.
        if self.slot.sustains() {
            return;
        }
        self.held = false;
        if self.after_fade == AfterFade::Restart {
            self.after_fade = AfterFade::Idle;
        }
        // One release a note: a VCA route holds the voice, so its ENV
        // releases it, not TAPE's FADE as well.
        self.slot.note_off(ctx, self.vca.bits != 0);
    }

    /// Fade to silence over `FADE` samples, then go idle as a fresh voice.
    /// A second call mid-fade does not restart it. Returns whether a note
    /// that came mid-fade was dropped unheard.
    pub fn kill(&mut self) -> bool {
        let dropped = self.after_fade == AfterFade::Note;
        self.after_fade = AfterFade::Idle;
        self.fade_out();
        dropped
    }

    pub(super) fn fade_out(&mut self) {
        if self.active && self.fade == 0 {
            self.fade = Self::FADE;
        }
    }

    /// The fade is over: back to fresh, then start a queued note.
    pub(super) fn fade_ended(&mut self, params: &ParamSnapshot, ctx: &mut EngineCtx<'_>) {
        let (after, held) = (self.after_fade, self.held);
        let (note, velocity, source) = (self.last_note, self.last_velocity, self.last_source);
        let then_plays = after != AfterFade::Idle;
        self.reset(params, then_plays, ctx.sym);
        if then_plays {
            // The slot holds `params`' kind, clean: `trigger` has none to rebuild.
            self.held = true;
            self.trigger(note, velocity, params, source, None, ctx);
            if !held {
                self.note_off(ctx);
            }
        }
    }
}
