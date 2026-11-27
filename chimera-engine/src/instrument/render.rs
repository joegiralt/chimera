// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::algo::engine::{FormantView, FormantViews};

use chimera_hal::BLOCK_SIZE;

#[cfg(any(test, feature = "test-support"))]
use super::NO_SOURCES;
use super::{
    AudioShared, DacBlocks, HEADS, Instrument, LFO_VIEW, SYM_CLEAR_BUDGET, Sides, mix_sided,
    new_sound,
};
use crate::dsp::ease::ease_coeff;
use crate::dsp::fx_bus::FxBus;
use crate::dsp::knobs::Pace;
use crate::dsp::tape_engine::Heads;
use crate::hw::MAX_PARTS;
use crate::project::PartId;
use crate::scope::ScopeWriter;
use crate::source_table::{AudioToken, GateView};
use crate::stream::port::{CtxBase, NoPorts, VoicePorts};
use crate::voice_alloc::VoiceIdx;

impl Instrument {
    /// The Part knobs land instead of gliding: an offline render that
    /// drives a knob block by block (the factory tapes' MORPH sweep) plays
    /// it exactly.
    pub fn land_knobs(&mut self) {
        self.knob_pace = Pace::Land;
    }

    /// Each Part's knobs this block (ADR 0112, 0116): what changed eased
    /// while a voice plays the Part, landed while none does and on a new
    /// Sound.
    fn ease_knobs(&mut self, shared: &AudioShared) {
        let mut playing = [false; MAX_PARTS];
        let k = matches!(self.knob_pace, Pace::Glide(_)).then_some(self.bend_k);
        let owns = self.owns(shared.mpe);
        for vi in VoiceIdx::ALL {
            let v = vi.index();
            if !self.alloc.slot(vi).is_free() {
                if let Some(p) = self.sounding[v] {
                    playing[p.index()] = true;
                }
                let own = self.own_of(&owns, v);
                self.voices[v].ease_own(own, k);
            }
        }
        self.ease_bend(shared, playing);
        // Each Part takes its delta's moves (ADR 0116): a quiet one, none.
        let pace = self.knob_pace;
        for ((knobs, part), playing) in self.knobs.iter_mut().zip(&shared.parts).zip(playing) {
            new_sound(knobs, part);
            let k = &mut knobs.0;
            let sound = (&part.params, &part.mod_state);
            if !k.quiet(sound, &part.knobs) {
                k.ease(sound, &part.knobs, playing.then_some(pace));
            }
        }
    }

    /// One block as the shells run it (spec § 4): `notes` (the load gate,
    /// the drain, ORBIT) and the render read the pool through the block's
    /// view, then the sources the voices hold are stored, holding
    /// compaction off.
    pub fn run_block(
        &mut self,
        sources: &mut AudioToken,
        out: (&mut FxBus, &mut DacBlocks, &mut ScopeWriter),
        shared: &AudioShared,
        notes: impl FnOnce(&mut Self, &GateView<'_>),
    ) {
        self.run_block_ported(sources, out, shared, &mut NoPorts, |inst, reads, _| {
            notes(inst, reads)
        });
    }

    /// `run_block`, the notes and the render reaching each streamed
    /// voice's port through `ports` (slice 1 § 7.1).
    pub fn run_block_ported<P: VoicePorts>(
        &mut self,
        sources: &mut AudioToken,
        (fx, dac, scope): (&mut FxBus, &mut DacBlocks, &mut ScopeWriter),
        shared: &AudioShared,
        ports: &mut P,
        notes: impl FnOnce(&mut Self, &GateView<'_>, &mut P),
    ) {
        {
            let reads = sources.begin_block();
            notes(self, &reads, ports);
            self.render_streamed(fx, dac, shared, scope, &reads, ports);
        }
        sources.store_sounding(self.source_mask());
    }

    /// `render_with` with no pool behind it (`NO_SOURCES`): tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn render(
        &mut self,
        fx: &mut FxBus,
        dac: &mut DacBlocks,
        shared: &AudioShared,
        scope: &mut ScopeWriter,
    ) {
        self.render_with(fx, dac, shared, scope, &NO_SOURCES);
    }

    /// Render one block into the three DAC pairs, TAPE's voices reading
    /// through the block's `src`: `dac.out()` after.
    pub fn render_with(
        &mut self,
        fx: &mut FxBus,
        dac: &mut DacBlocks,
        shared: &AudioShared,
        scope: &mut ScopeWriter,
        src: &GateView<'_>,
    ) {
        self.render_streamed(fx, dac, shared, scope, src, &mut NoPorts);
    }

    /// `render_with`, each streamed voice reading through its port from
    /// `ports` (slice 1 § 7.1).
    pub fn render_streamed<P: VoicePorts>(
        &mut self,
        fx: &mut FxBus,
        dac: &mut DacBlocks,
        shared: &AudioShared,
        scope: &mut ScopeWriter,
        src: &GateView<'_>,
        ports: &mut P,
    ) {
        // The reverb TYPE's extra, and GRAIN's (ADR 0202).
        self.rev_extra = self.rev_bill.step(shared.fx.reverb.kind)
            + crate::dsp::delay::extra_cost(&shared.fx.delay)
            + crate::part_eq::bill::wash(&shared.fx.reverb, self.smart_load(shared))
            + crate::comp_key::bill::of(shared.fx.comp.key);
        let (_, cents) = self
            .tune_ease
            .step(f32::from(shared.tune), ease_coeff(self.sample_rate.get()));
        self.tune = cents / 100.0;
        self.fade_replaced(shared);
        self.recost(shared);
        self.restart_switched(shared);

        // 1. Voices into their part's mono bus. The first voice of a part is
        //    copied, not added, so a lone voice reaches the bus bit-for-bit.
        let mut written = [false; MAX_PARTS];
        let mut clip = [crate::meter::Clip::ZERO; MAX_PARTS];
        for bus in self.buses.iter_mut() {
            bus.fill(0.0);
        }
        let mut block = [0.0f32; BLOCK_SIZE];
        let mut sides: Sides = [None; MAX_PARTS];
        // 0. Notes that waited on the clear budget, their voices idle, start
        //    before the voices render: let in this block, one sounds in it.
        self.clear_backlog = false;
        self.refresh_bills(shared, src, ports.stats());
        self.start_waiting(shared, src, ports);
        self.serve_resnaps();
        #[cfg(feature = "probe")]
        let t0 = crate::probe::now();
        self.ease_knobs(shared);
        // 9: the knobs' ease, reads and glides (ADR 0115).
        #[cfg(feature = "probe")]
        crate::probe::acc(9, crate::probe::now().wrapping_sub(t0));
        for vi in VoiceIdx::ALL {
            let v = vi.index();
            // Free, or booked but never sounded: nothing to render. A
            // booked one is freed as step 5 frees any, once nothing waits
            // on it (a shed deferred note).
            let Some(q) = self.sounding[v].filter(|_| !self.alloc.slot(vi).is_free()) else {
                ports.drop_ring(vi);
                if !self.alloc.slot(vi).is_free() {
                    self.free_if_quiet(vi);
                }
                continue;
            };
            let p = q.index();
            let part = &shared.parts[p];
            let port = self.port_of(v);
            // A glide's or re-snap's tuning eases at its pace.
            let off = self.tuned.step(v);
            let base = CtxBase {
                sym: &mut self.sym,
                src,
                part: q,
                tune: self.tune + off,
            };
            let voice = &mut self.voices[v];
            voice.set_pitch_ramps(self.ramps & 1 << p != 0);
            let side = &mut sides[p];
            let (knobs, clock) = (&self.knobs[p].0, &self.lfo_clocks[p]);
            ports.ctx(base, vi, port, |ctx| {
                #[cfg(feature = "bench-warm")]
                crate::warm::twice(voice, &mut |voice| {
                    voice.render_knobs(
                        &mut block,
                        &part.params,
                        &part.mod_state,
                        knobs,
                        Some(clock),
                        ctx,
                        side,
                    )
                });
                #[cfg(not(feature = "bench-warm"))]
                voice.render_knobs(
                    &mut block,
                    &part.params,
                    &part.mod_state,
                    knobs,
                    Some(clock),
                    ctx,
                    side,
                );
            });
            self.age_stream(vi);
            // Killed, rebuilt or ended: its deck no longer tends the ring.
            if !self.voices[v].streams() {
                ports.drop_ring(vi);
            }
            clip[p] = clip[p].max(self.voices[v].filter_clip());
            if written[p] {
                for (b, &s) in self.buses[p].iter_mut().zip(&block) {
                    *b += s;
                }
            } else {
                self.buses[p] = block;
                written[p] = true;
            }
            // 5. A released voice whose engine went quiet, or a shed one whose
            //    fade ended, is free again.
            //    Read right after rendering the note the voice plays *now*,
            //    so a steal or retrigger since the last block is never freed
            //    by a report about the note it replaced.
            //    A voice with a note waiting keeps it for step 6.
            self.free_if_quiet(vi);
        }
        // 6. Waiting notes whose voices went idle this block start, oldest
        //    first, behind any the budget still queues.
        self.start_waiting(shared, src, ports);
        // 7. Every Part's LFO clock steps a block, playing or not.
        self.step_lfo_clocks(shared);

        self.publish_heads();
        self.publish_lfo_view();
        crate::meter::publish_sounding_parts(self.sounding_set());
        self.publish_pads();
        self.clear_left = SYM_CLEAR_BUDGET;

        // 1b. Each Part's EQ, before its level, pan and sends (ADR 0284).
        self.part_eq(shared, &written, &mut sides);
        // 1b'. Each Part's WIDTH on its side (ADR 0294), before the meters.
        self.part_widths(shared, &mut sides);
        // 1c. Each Part's peak for MIXER › PRT's meters (ADR 0293), bank
        // 2's, only while they're up.
        if crate::part_peaks::watched() {
            let b = crate::part_peaks::kern::PeaksBlock {
                buses: &self.buses,
                sides: &sides,
                written: &written,
            };
            crate::part_peaks::door::through(|d| d.peaks().run(b));
        }
        // 2-4.
        let scope_block = mix_sided(
            (&self.buses, &sides),
            &written,
            &mut self.sends,
            &mut self.mix,
            (fx, Some(self.eq.get())),
            shared,
            self.tempo,
            self.sample_rate.get(),
            dac,
        );
        // The MST page's GR meter and the synced reverb cells' clock:
        // relaxed stores, never block.
        crate::meter::MASTER_GR.publish(fx.master_gr_db());
        // Each Part's LEVEL LED: one atomic max, held until the UI takes it.
        for (m, c) in crate::meter::FILTER_CLIP.iter().zip(clip) {
            m.raise(c);
        }
        crate::meter::publish_rev_clock(self.tempo, fx.reverb().fold(), fx.delay().fold());

        // Oscilloscope: every part's bus, before pan and level.
        scope.write(&scope_block);
        // A key the readout holds that no voice does was lost (a dropped
        // note-off): let it go.
        if !self.alloc.slots().iter().any(|s| s.held() && !s.dying()) && crate::played::any_held() {
            crate::played::clear_held();
        }
        // The block is over: the next may carry other patches.
        self.costed = 0;
    }

    /// Each written Part's bus (and side) through its EQ, in bank 2 behind
    /// the EQ's door (ADR 0284): bank 1's stub. With every Part flat, off
    /// and settled, no call: the buses as the voices left them, bit for
    /// bit. A closed door plays them flat and puts the EQ at rest, so a
    /// reopened door starts each Part from flat, never from stale taps.
    #[inline(never)]
    fn part_eq(&mut self, shared: &AudioShared, written: &[bool; MAX_PARTS], sides: &mut Sides) {
        let eqs = self.eq.get();
        if !eqs.any_live()
            && shared.parts.iter().all(|p| p.mix.eq.is_flat())
            && !shared.fx.comp.smart.listens()
        {
            return;
        }
        let b = crate::part_eq::dsp::PartsBlock {
            buses: &mut self.buses,
            sides,
            written,
            parts: &shared.parts,
            smart: shared.fx.comp.smart,
            wash: shared.fx.reverb.role,
            sample_rate: self.sample_rate.get(),
        };
        use crate::part_eq::door::{Ask, through};
        if through(|d| d.eq().run(Ask::Parts(&mut *eqs, b))).is_none() {
            *eqs = crate::part_eq::PartEqs::REST;
        }
    }

    /// Each Part's side times its WIDTH, eased, in bank 2 behind the
    /// stereo's door (ADR 0294): bank 1's stub, the door call alone (the
    /// stage's own check returns at once with every WIDTH at rest, every
    /// side bit for bit). A closed door leaves the sides as panned and the
    /// WIDTHs at rest.
    #[inline(never)]
    fn part_widths(&mut self, shared: &AudioShared, sides: &mut Sides) {
        let parts = &shared.parts;
        let (w, sr) = (&mut self.widths, self.sample_rate);
        if crate::stereo::door::through(|d| d.widths().run(w, sides, parts, sr)).is_none() {
            self.widths = crate::stereo::PartWidths::REST;
        }
    }

    /// Each Part's EQ state: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn part_eqs(&mut self) -> &crate::part_eq::PartEqs {
        self.eq.get()
    }

    /// Each Part's newest sounding Algo voice's formant view (plan Ruling
    /// 8), not `sounding` where none does: the shells publish them once a
    /// block, and the OP page draws the edited Part's. Into `out`, the
    /// buffer's slot, and out of line: the audio interrupt stays small.
    #[inline(never)]
    pub fn formant_views_into(&self, out: &mut FormantViews) {
        let mut age = [None; MAX_PARTS];
        *out = [FormantView::NONE; MAX_PARTS];
        for vi in VoiceIdx::ALL {
            let (v, s) = (vi.index(), self.alloc.slot(vi));
            if s.is_free() || !self.voices[v].is_active() {
                continue;
            }
            let Some(p) = self.sounding[v].map(PartId::index) else {
                continue;
            };
            if let Some(f) = self.voices[v].formant_view()
                && age[p].is_none_or(|a| s.age() >= a)
            {
                age[p] = Some(s.age());
                out[p] = FormantView::live(f);
            }
        }
    }

    /// `formant_views_into` by value: the tests'.
    pub fn formant_views(&self) -> FormantViews {
        let mut out = [FormantView::NONE; MAX_PARTS];
        self.formant_views_into(&mut out);
        out
    }

    /// Every Part's FREE LFO clock a block on, at its stored RATEs (ADR
    /// 0135; the LFOs are not modulation targets). Never inlined: its
    /// count is `LfoClock::RESERVE`'s.
    #[inline(never)]
    fn step_lfo_clocks(&mut self, shared: &AudioShared) {
        let step = BLOCK_SIZE as f32 / self.sample_rate.hz();
        for (c, part) in self.lfo_clocks.iter_mut().zip(&shared.parts) {
            c.advance(&part.params.lfos, step);
        }
    }

    /// The LFO page's playheads (ADR 0177): the watched Part's newest
    /// sounding voice's phase in each slot. A load and three stores a
    /// block, none while no LFO page is up. Out of line: the audio
    /// interrupt stays small.
    #[inline(never)]
    fn publish_lfo_view(&self) {
        let Some(part) = LFO_VIEW.watched() else {
            return;
        };
        let mut newest = None;
        for vi in VoiceIdx::ALL {
            let (v, s) = (vi.index(), self.alloc.slot(vi));
            if !s.is_free()
                && self.sounding[v].map(PartId::index) == Some(part)
                && self.voices[v].is_active()
                && newest.is_none_or(|(a, _)| s.age() >= a)
            {
                newest = Some((s.age(), v));
            }
        }
        LFO_VIEW.publish_all(part, newest.map(|(_, v)| self.voices[v].lfo_view_phases()));
    }

    /// The strip's heads (spec § 3): each Part's newest voice playing
    /// TAPE, none where no voice does. One store a Part a block.
    fn publish_heads(&self) {
        let mut newest = [(0, Heads::NONE); MAX_PARTS];
        for vi in VoiceIdx::ALL {
            let (v, s) = (vi.index(), self.alloc.slot(vi));
            let h = self.voices[v].heads();
            let Some(p) = self.sounding[v] else {
                continue;
            };
            let n = &mut newest[p.index()];
            if h != Heads::NONE && (n.1 == Heads::NONE || s.age() >= n.0) {
                *n = (s.age(), h);
            }
        }
        for (p, &(_, h)) in newest.iter().enumerate() {
            HEADS.publish(p, h);
        }
    }
}
