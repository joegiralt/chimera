// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::BLOCK_SIZE;

use crate::addr::{BlockRef, Blocks, ParamAddr};
use crate::block::apply_offset;
use crate::dsp::algo::engine::AlgoLive;
use crate::dsp::algo::params::AlgoParams;
use crate::dsp::dc_blocker::DcBlocker;
use crate::dsp::drum::sound::RouteOffsets;
use crate::dsp::drum::types::SampleRate;
use crate::dsp::ease::{Ramp, at, step_of};
use crate::dsp::engines::{EngineCtx, EngineSlot, SlotKind};
use crate::dsp::envelope::{EnvMods, Envelope};
use crate::dsp::filter::stability;
use crate::dsp::filter::{Fed, Filter, FilterMods, FilterStability, Spread};
use crate::dsp::gate::AmpGate;
use crate::dsp::knobs::Knobs;
use crate::dsp::lfo::{Lfo, LfoClock};
use crate::dsp::lpg::Lpg;
use crate::dsp::modulator::{EnvSlot, LfoSlot};
use crate::dsp::skips::{self, Skip};
use crate::dsp::voice_fx::VoiceFx;
use crate::dsp::voice_fx::params::Place;
use crate::hw::{Cost, MAX_VOICES, VOICE_CHAIN_BYTES, VOICE_RAM_BUDGET};
use crate::meter::Clip;
use crate::modulation::{
    FixedCol, MAX_MOD_SOURCES, ModSource, ModState, SourceBits, amount_scale, note_source,
};
use crate::params::{EngineType, EnvParams, FilterParams, ParamSnapshot};
use crate::project::SourceId;
use crate::stereo::VoicePan;
use crate::taps::{TapLane, TapRows, tap_vca};
use crate::voice_alloc::VoiceIdx;
use crate::{MidiNote, Velocity};

mod cost;
mod init;
mod note;
mod query;

pub use cost::HighNote;

// ADR 0013: the voice pool fits D2 SRAM beside the DMA buffers, on both targets.
const _: () = assert!(core::mem::size_of::<[Voice; MAX_VOICES]>() <= VOICE_RAM_BUDGET);
// ADR 0051: a voice is its chain plus one engine, and the chain can't grow
// unnoticed.
const _: () = assert!(
    core::mem::size_of::<Voice>() <= VOICE_CHAIN_BYTES + core::mem::size_of::<EngineSlot>()
);

/// The voice's DC blocker corner (ADR 0060): after the last nonlinear
/// stage, −0.26 dB at 20 Hz, settled in 0.1 s.
pub const DC_HZ: f32 = 5.0;

/// An engine that ends with the voice past this (−80 dB) would end on a
/// step: the DC blocker's tail after a fast release (private #487).
const END_STEP: f32 = 1.0e-4;

/// A voice's own expression targets (`Voice::ease_own`): its MPE member
/// channel's bend in semitones and timbre, its key's pressure.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Own {
    pub bend: f32,
    pub press: f32,
    pub timbre: f32,
}

/// Complete voice signal chain:
/// [Engine] → [FX PRE] → [Filter] → [FX POST] → [tap-VCA] → [DC blocker] → [VCA]
/// Modulators: three envelopes, three LFOs
pub struct Voice {
    /// The engine it plays, and so the engine it last played.
    slot: EngineSlot,
    /// Its place in the pool: whom the sympathetic slots are lent to.
    id: VoiceIdx,
    sample_rate: u32,
    /// Slot rebuilds since `init_in_place`, wrapping: `reset` keeps it.
    rebuilds: u16,
    /// The FX slot, PRE or POST the filter (ADR 0155).
    fx: VoiceFx,
    filter: Filter,
    /// The filter's chip, this slot's (STABILITY, ADR 0168).
    stab: FilterStability,
    /// The FB amount the last block ended on: this block's ramps from it.
    fb_last: f32,
    /// The last block's LEVEL clip, for the LED: 0 while the clipper is
    /// off or the voice idle.
    filter_clip: Clip,
    /// The amp gate after the filter (ADR 0110).
    gate: AmpGate,
    /// DC from the stages before it (ADR 0060).
    dc: DcBlocker,
    /// The VCA's low-pass gate (ADR 0195): its state while LPG, DECAY or
    /// STRIKE is up.
    lpg: Lpg,
    /// OUT LEVEL × the engine's gain, ramped across each block.
    volume: Ramp,
    /// OUT PAN and BASE as the last block played them (`LastPlayed`).
    last: Option<LastPlayed>,
    envs: [Envelope; 3],
    lfos: [Lfo; 3],
    /// The ENV destinations' sums from the last block's matrix (spec § Signal flow 1).
    env_mods: [EnvMods; 3],
    /// The sources' values from the last block; the VCA's other routes
    /// ramp from them.
    mod_values: [f32; MAX_MOD_SOURCES],
    /// Its own key's pressure, 0..1, glided (`ease_own`): PRESSURE reads
    /// it or the channel's, the higher.
    press: f32,
    /// Its own MPE member channel's bend in semitones, on top of the
    /// Part's, and timbre, 0..1, beside the Part's channel's (ADR 0252):
    /// glided as `press`.
    bend: f32,
    timbre: f32,
    /// The routes into VCA this voice plays.
    vca: VcaRoutes,
    /// The taps' amounts the last block played (`TapRoutes::amounts`), so
    /// every amount ramps from them: 8 B as stored `i8`s, scaled where read,
    /// not 32 as `f32`s (ADR 0101's 2,112 B voice chain).
    tap_amt: [[i8; 4]; 2],
    /// A note-on since the last block: its ENV destinations are recomputed
    /// with its own VEL and NOTE before the modulators run.
    retrigger: bool,
    active: bool,
    last_note: MidiNote,
    last_velocity: Velocity,
    /// The velocity the VCA's VEL played last block: a re-strike's ramps
    /// from it (private #483).
    vca_velocity: Velocity,
    /// The VCA's gain at the last block's end, in 65 535ths: how loud the
    /// note is, for a streamed steal (`admit::Age::level`).
    level: u16,
    /// The source the last note, or the one waiting, plays (TAPE).
    last_source: Option<SourceId>,
    /// Samples left of a fade-out (`kill`, a switch); 0 when not
    /// fading. Never set on an inactive voice.
    fade: u16,
    /// What starts when the fade ends.
    after_fade: AfterFade,
    /// Key down since the last note-on.
    held: bool,
    /// The modulated settings of the last block rendered. A fade keeps
    /// them, so a new Sound never reaches the sound it fades out.
    played: ParamSnapshot,
    played_live: AlgoLive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AfterFade {
    Idle,
    /// The held note, on the Sound's new kind; a key up cancels it.
    Restart,
    /// A note-on that came mid-fade: `last_note`.
    Note,
}

/// AMP's BASE as a voice plays it (ADR 0292), 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
struct VcaBase(f32);

/// What a sounding note's last block played, for this block to ramp from
/// (ADR 0292, 0294): kept apart from `played`, which a retrigger's copy of
/// the stored Sound overwrites (routes off, knobs at their targets). `None`
/// before a fresh note's first block: it starts on its own values.
#[derive(Clone, Copy, Debug, PartialEq)]
struct LastPlayed {
    /// OUT PAN, its routes on.
    pan: VoicePan,
    /// AMP's BASE, as glided.
    base: VcaBase,
}

/// AMP's BASE across a block (ADR 0292): the value the voice played last
/// block, and this block's.
#[derive(Clone, Copy, Debug, PartialEq)]
struct BaseRamp {
    from: f32,
    to: f32,
}

impl BaseRamp {
    /// 0 at both ends: the zeroed buffer as it is, no fill.
    fn is_zero(self) -> bool {
        self.from == 0.0 && self.to == 0.0
    }
}

/// The VCA's gain buffer at a block's start: AMP's BASE (ADR 0292) from
/// the last block's to this one's, ramped. A steady BASE steps by +0, so
/// each sample is BASE + 0: 0 is the +0-filled buffer it replaced, bit for
/// bit. Out of line and sized: one rolled loop, not 64 stores in the
/// voice's render.
#[inline(never)]
#[optimize(size)]
fn vca_start(gain: &mut [f32; BLOCK_SIZE], base: BaseRamp) {
    let step = step_of((base.from, base.to), BLOCK_SIZE);
    for (i, g) in gain.iter_mut().enumerate() {
        *g = at(base.from, step, i);
    }
}

/// The routes into VCA a voice plays, kept from the last block before a
/// fade (spec § 4; a fading voice keeps its routes).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct VcaRoutes {
    bits: SourceBits,
    /// The stored amount per source, scaled where read: 9 B, not 33 as
    /// `f32`s, which keeps room in the voice chain (ADR 0101).
    amount: [i8; MAX_MOD_SOURCES],
}

impl VcaRoutes {
    /// The fixed VCA column's routes.
    fn of(m: &ModState) -> Self {
        let mut r = Self {
            bits: m.fixed_present(FixedCol::Vca),
            ..Self::default()
        };
        if r.bits != 0 {
            for (s, a) in r.amount.iter_mut().enumerate() {
                *a = m.fixed_amount(s, FixedCol::Vca);
            }
        }
        r
    }

    /// Source `s`'s `amount / 127`.
    fn scale(&self, s: usize) -> f32 {
        amount_scale(self.amount[s])
    }

    fn has(&self, source: usize) -> bool {
        self.bits & (1 << source) != 0
    }
}

// `reset` overwrites fields in place without dropping them.
const _: () = assert!(!core::mem::needs_drop::<Voice>());

impl Default for Voice {
    fn default() -> Self {
        Self::new(chimera_hal::SAMPLE_RATE)
    }
}

impl Voice {
    /// The chain's floor: engine costs are bench per-voice minus this. The
    /// bench's `FLOOR` row (an Algo patch with every LEVEL at 0) measured 5 on
    /// 2026-09-27; 10 was kept, erring high. ADR 0060 adds the DC blocker
    /// (6.5 instructions a sample), the stages' ease (1.3) and the ramps of
    /// OUT LEVEL and filter LEVEL (about 2 each): 11.8 × 1.46 × 1.1 = 19,
    /// by ADR 0056's host method; 29, rounded up. The stages' ease is the
    /// Part's knobs' now (ADR 0112), a Part's not a voice's: kept, erring
    /// high. ADR 0110's amp gate costs nothing while the key is down; from
    /// note-off it scans the engine's block and the voice's (3 instructions
    /// a sample each) and ramps (4), a host count of 10 × 1.46 × 1.1 = 16 a
    /// sample in a release; billed always, 6 over the 30.
    pub const CHAIN_COST: Cost = Cost(36);

    /// A `kill` ramps to silence over this many samples (ADR 0027).
    pub const FADE: u16 = 2 * BLOCK_SIZE as u16;

    /// No route into VCA, and the engine can't end the note itself: a TAPE
    /// loop has no end (spec § 2), nor does VA, so its key holds it, as a
    /// VCA route from a source other than an ENV does.
    #[inline(always)]
    fn key_gates(&self) -> bool {
        self.vca.bits == 0 && matches!(self.slot, EngineSlot::Tape(_) | EngineSlot::Va(_))
    }

    /// A VCA source still holds the voice (spec § 4): an ENV slot per its
    /// TYPE and FORM, anything else while the key is held.
    #[inline(always)]
    fn vca_holds(&self) -> bool {
        let key = self.held;
        self.base_holds()
            || ModSource::ALL
                .iter()
                .filter(|s| self.vca.has(s.index()))
                .any(|s| match s.env_slot() {
                    Some(e) => self.envs[e.index()].holds(key),
                    None => key,
                })
    }

    /// AMP's BASE above 0 holds the voice as the engine would with no
    /// route (ADR 0292): ALGO, MODAL and DRUM until their own tails end,
    /// TAPE and VA (which never end) while the key is down.
    #[inline(always)]
    fn base_holds(&self) -> bool {
        self.played.out.vca > 0.0
            && match self.slot {
                EngineSlot::Tape(_) | EngineSlot::Va(_) => self.held,
                EngineSlot::Algo(_)
                | EngineSlot::Modal(_)
                | EngineSlot::Drum(_)
                | EngineSlot::Prism(_) => true,
            }
    }

    /// One block of its own bend (semitones), pressure and timbre (0..1)
    /// toward `to`, glided at the KNOB coefficient `k`, or landed with none.
    pub fn ease_own(&mut self, to: Own, k: Option<f32>) {
        use crate::dsp::knobs::ease_expr;
        ease_expr(&mut self.bend, to.bend, k);
        ease_expr(&mut self.press, to.press, k);
        ease_expr(&mut self.timbre, to.timbre, k);
    }

    /// `render_knobs` on the stored knobs, uneased: a voice on its own.
    pub fn render(
        &mut self,
        output: &mut [f32; BLOCK_SIZE],
        params: &ParamSnapshot,
        mod_state: &ModState,
        ctx: &mut EngineCtx<'_>,
    ) {
        self.render_knobs(
            output,
            params,
            mod_state,
            &Knobs::UNPRIMED,
            None,
            ctx,
            &mut None,
        );
    }

    /// One block of `params` with its Part's `knobs` in place of the stored
    /// values they glide (ADR 0112), and of the FREQ/Q amounts. Its FREE
    /// LFOs play the Part's `clock` (ADR 0135); without one (a voice on its
    /// own) they run their own phase.
    /// A DRUM hit off centre (its pad's PAN) leaves its mid in `output`
    /// and adds its side to `side` (`MidSide::split`); so does a note of
    /// any other engine off centre by OUT PAN (ADR 0294, `out_pan`).
    #[expect(
        clippy::too_many_arguments,
        reason = "the block kernel's inputs, read where they live: bundling them would only be unpacked here"
    )]
    pub fn render_knobs(
        &mut self,
        output: &mut [f32; BLOCK_SIZE],
        params: &ParamSnapshot,
        mod_state: &ModState,
        knobs: &Knobs,
        clock: Option<&LfoClock>,
        ctx: &mut EngineCtx<'_>,
        side: &mut Option<[f32; BLOCK_SIZE]>,
    ) {
        // Read before the block: a note ending in it is placed to its end,
        // a pad's hit by its pad, any other note by OUT PAN.
        let pan = self.drum_pan();
        let placed = self.out_pans();
        self.render_mono(output, params, mod_state, knobs, clock, ctx);
        let to = self.played.out.pan;
        // From the last block's place; a fresh note's from its own.
        let from = self.last.map_or(to, |l| l.pan);
        self.last = Some(LastPlayed {
            pan: to,
            base: VcaBase(self.played.out.vca),
        });
        if let Some(ms) = pan {
            ms.split(output, side);
        } else if placed {
            self.out_pan(output, side, from, to);
        }
    }

    /// OUT PAN places this voice's notes (ADR 0294): every engine's but
    /// DRUM's, whose hits its pads place; a voice sounding.
    #[inline(always)]
    fn out_pans(&self) -> bool {
        match self.slot {
            EngineSlot::Algo(_)
            | EngineSlot::Modal(_)
            | EngineSlot::Tape(_)
            | EngineSlot::Va(_)
            | EngineSlot::Prism(_) => self.active,
            EngineSlot::Drum(_) => false,
        }
    }

    /// OUT PAN (ADR 0294): the note placed from `from` (the last block's
    /// place) to `to` (this block's), its side into `side`, in bank 2
    /// behind `StereoDoor`. Centred both ends, no call: the bus as it was,
    /// bit for bit.
    #[inline(always)]
    fn out_pan(
        &self,
        output: &mut [f32; BLOCK_SIZE],
        side: &mut Option<[f32; BLOCK_SIZE]>,
        from: VoicePan,
        to: VoicePan,
    ) {
        if from.off_centre() || to.off_centre() {
            crate::stereo::door::through(|d| d.pan().run(output, side, from, to));
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "a voice's block, its stages in signal order over shared locals (hot path); splitting it is chimera#30"
    )]
    fn render_mono(
        &mut self,
        output: &mut [f32; BLOCK_SIZE],
        params: &ParamSnapshot,
        mod_state: &ModState,
        knobs: &Knobs,
        clock: Option<&LfoClock>,
        ctx: &mut EngineCtx<'_>,
    ) {
        let sample_rate = self.sample_rate();

        // The Sound changed engine or model: fade the old one out; a held
        // note then restarts on the new one. A hit never restarts, nor
        // does a note on DRUM, which only a pad's hit sounds.
        if self.active && self.fade == 0 && self.switched(params) {
            let drum = |k: SlotKind| k == SlotKind::Drum;
            if self.held && !drum(self.slot.kind()) && !drum(SlotKind::of(params)) {
                self.after_fade = AfterFade::Restart;
            }
            self.fade_out();
        }

        if !self.active {
            output.fill(0.0);
            self.filter_clip = Clip::ZERO;
            return;
        }

        // The FX slot runs, and fades its gate, as the allocator bills it: by
        // the stored settings. OFF runs nothing, so a switch to or from OFF
        // closes or opens the gate as the TYPE fade moves the side: the wet
        // share goes as t², both 20 ms, continuous at both ends. Kept so:
        // OFF's voice pays nothing once the fade ends, and no gate is left
        // open on a type that isn't there.
        let fx_on = Self::fx_runs(
            if self.fade == 0 { params } else { &self.played },
            mod_state,
        );
        // AMP's BASE as the last block played it (ADR 0292, `last`): this
        // block's ramps from it; a fresh note's starts on its own.
        let base_from = self.last.map(|l| l.base);
        // A fading voice keeps the settings it last played; else the stored
        // ones, with the Part's knobs on their way in their place. The
        // routes' offsets go on after the modulators.
        if self.fade == 0 {
            let (m, live) = (&mut self.played, &mut self.played_live);
            m.clone_from(params);
            *live = AlgoLive::from_params(params.algo());
            knobs.apply(m, live);
            // A hit's pad FILTER and AMP over the Part's (ADR 0269),
            // following the pad's live edits, glided.
            if let EngineSlot::Drum(d) = &mut self.slot {
                d.follow(ctx.part);
                d.overlay(m);
            }
        }
        let key = self.held;
        // Each VCA amount ramps from the last block's (private #180); a fresh
        // note's starts on its own.
        let was = self.vca;
        if self.fade == 0 {
            self.vca = VcaRoutes::of(mod_state);
        }
        let vca = self.vca;
        let was = if base_from.is_some() { was } else { vca };
        // The VCA's gain (spec § 4): 64 samples on the audio stack, only
        // with a route into VCA, from AMP's BASE (ADR 0292; 0, a stored
        // Sound's, is today's zeroed start).
        let to = self.played.out.vca;
        let base = BaseRamp {
            from: base_from.map_or(to, |b| b.0),
            to,
        };
        // A block whose last route went (deleted, or the matrix cleared):
        // the routes ramp out from the last block's into the engine's own
        // pass-through (private #180), never a step. Steady, no buffer, as ever.
        let bypass_in = vca.bits == 0 && was.bits != 0;
        let mut gain = (vca.bits != 0 || bypass_in).then_some([0.0f32; BLOCK_SIZE]);
        // BASE ramps on into the pass-through's unity, the routes' share
        // ramping out below
        let base = BaseRamp {
            to: if bypass_in { 1.0 } else { base.to },
            ..base
        };
        if let Some(g) = gain.as_mut().filter(|_| !base.is_zero()) {
            vca_start(g, base);
        }
        // A route deleted or moved to another source ramps out from the
        // last block's amount, as a turned one does.
        let heard = |s: usize| vca.has(s) || was.has(s);
        // The last block's sources; on a retrigger, the new note's VEL and NOTE.
        let mut v = self.mod_values;
        let retrigger = core::mem::take(&mut self.retrigger);
        if retrigger {
            v[ModSource::Vel.index()] = self.last_velocity.unit();
            v[ModSource::Note.index()] = note_source(self.last_note);
            v[ModSource::Wheel.index()] = knobs.wheel();
            v[ModSource::Press.index()] = knobs.press().max(self.press);
            v[ModSource::Timbre.index()] = knobs.timbre().max(self.timbre);
            let mut next = [EnvMods::NONE; 3];
            for d in 0..mod_state.num_dests() {
                if let BlockRef::Env(s) = mod_state.dest(d).block {
                    env_mod(&mut next[s.index()], mod_state, d, &v);
                }
            }
            self.env_mods = next;
        }
        // LFO DEPTH's routes, the last block's sums, before the LFOs run
        // (ADR 0250); a fading voice keeps the depth it last played.
        if self.fade == 0 {
            let lfos = &mut self.played.lfos;
            depth::through(|d| (d.run)(mod_state, &v, lfos));
        }
        // The modulators run every block, fading or not, from the settings
        // the voice plays (spec § Signal flow 1), but one no route reads:
        // an ENV, or an LFO but on a DRUM hit's pads or the LFO page's Part
        // (ADR 0373). It reads 0 and keeps its state till a route comes.
        let src = &self.played;
        let mut mod_values = [0.0f32; MAX_MOD_SOURCES];
        let gliding = knobs.routes_read_bits();
        let read = if skips::forced(Skip::Modulators) {
            SourceBits::MAX
        } else {
            mod_state.sources_read() | gliding | was.bits
        };
        let shown = matches!(self.slot, EngineSlot::Drum(_))
            || crate::instrument::LFO_VIEW.watched() == Some(ctx.part.index());
        for (s, env) in EnvSlot::ALL.iter().zip(self.envs.iter_mut()) {
            let i = ModSource::of_env(*s).index();
            if read & (1 << i) == 0 {
                continue;
            }
            let feed = gain
                .as_mut()
                .filter(|_| heard(i))
                .map(|g| (g, (was.scale(i), vca.scale(i))));
            mod_values[i] = env.run_block(
                &src.envelopes[s.index()],
                &self.env_mods[s.index()],
                key,
                sample_rate,
                feed,
            );
        }
        for (s, lfo) in LfoSlot::ALL.iter().zip(self.lfos.iter_mut()) {
            if !shown && read & (1 << ModSource::of_lfo(*s).index()) == 0 {
                continue;
            }
            let p = &src.lfos[s.index()];
            if let Some(c) = clock {
                lfo.follow(p, c.phases()[s.index()]);
            }
            mod_values[ModSource::of_lfo(*s).index()] = lfo.run_block(p, sample_rate);
        }
        mod_values[ModSource::Vel.index()] = self.last_velocity.unit();
        mod_values[ModSource::Note.index()] = note_source(self.last_note);
        mod_values[ModSource::Wheel.index()] = knobs.wheel();
        mod_values[ModSource::Press.index()] = knobs.press().max(self.press);
        mod_values[ModSource::Timbre.index()] = knobs.timbre().max(self.timbre);
        // A hit's pad mod envelope, LFO and routes (ADR 0269): zero unrouted.
        let pad = match &mut self.slot {
            EngineSlot::Drum(d) => d.mods_block(
                LfoSlot::ALL.map(|s| mod_values[ModSource::of_lfo(s).index()]),
                self.last_velocity,
                SampleRate::new(sample_rate).unwrap_or(SampleRate::HW),
            ),
            _ => RouteOffsets::NONE,
        };
        // The other VCA sources ramp from their last block's value.
        for (s, &cur) in mod_values.iter().enumerate() {
            if let Some(gain) = gain.as_mut().filter(|_| heard(s))
                && ModSource::ALL[s].env_slot().is_none()
            {
                let (a, last) = (vca.scale(s), self.mod_values[s]);
                let (from, step) = if was.amount[s] == vca.amount[s] {
                    (a * last, a * (cur - last) / BLOCK_SIZE as f32)
                } else {
                    let from = was.scale(s) * last;
                    (from, (a * cur - from) / BLOCK_SIZE as f32)
                };
                for (n, g) in gain.iter_mut().enumerate() {
                    *g += from + step * n as f32;
                }
            }
        }

        // A fading voice keeps the settings it last played.
        if self.fade == 0 {
            // Every routed destination gets its offset through its block's
            // spec (spec §4).
            let (m, live) = (&mut self.played, &mut self.played_live);
            live.routed = mod_state.algo_levels_routed();
            live.morph_routed =
                mod_state.moves_addr(ParamAddr::new(BlockRef::Algo, AlgoParams::MORPH));
            // The fixed FREQ, Q and FX columns; VCA's is per sample, above.
            // None routed and none gliding out: each sum is 0, no call.
            let cols = [FixedCol::Freq, FixedCol::Q, FixedCol::Fx];
            let unrouted = !skips::forced(Skip::FixedColumns)
                && cols.iter().all(|&c| mod_state.fixed_present(c) == 0)
                && gliding == 0;
            for c in cols.into_iter().filter(|_| !unrouted) {
                let off = knobs.fixed_sum(mod_state, c, &mod_values);
                let a = c.addr();
                if off != 0.0
                    && let Some(mut blk) = m.block_mut(a.block)
                {
                    apply_offset(&mut *blk, a.param, off);
                }
            }
            let mut next = [EnvMods::NONE; 3];
            for d in 0..mod_state.num_dests() {
                let a = mod_state.dest(d);
                if let BlockRef::Env(s) = a.block {
                    // ENV destinations reach their slot next block.
                    env_mod(&mut next[s.index()], mod_state, d, &mod_values);
                    continue;
                }
                // LFO DEPTH's sum is next block's, from `mod_values`.
                if let BlockRef::Lfo(_) = a.block {
                    continue;
                }
                let off = mod_state.sum_for(d, &mod_values);
                if off != 0.0 {
                    if live.offset(a, off) {
                        continue;
                    }
                    // Modulatable addresses are always Sound blocks (`voice_reads`).
                    if let Some(mut blk) = m.block_mut(a.block) {
                        apply_offset(&mut *blk, a.param, off);
                    }
                }
            }
            self.env_mods = next;
            // The pad's routes after the Part's.
            if pad.cutoff() != 0.0 {
                apply_offset(&mut m.filter, FilterParams::CUTOFF, pad.cutoff());
            }
            if pad.reso() != 0.0 {
                apply_offset(&mut m.filter, FilterParams::RESONANCE, pad.reso());
            }
            // The wheel goes on after the routes: the same pitch path,
            // past PITCH's range; an MPE note's own on top.
            let bend = knobs.bend() + self.bend;
            if bend != 0.0 {
                m.pitch.pitch += bend;
            }
        }
        self.mod_values = mod_values;
        let (m, live) = (&self.played, &self.played_live);

        // The taps (spec § 6), live on ALGO only: each amount ramps from the
        // last block's, and the engine captures the ops some ramp reads.
        let (from, to) = if m.engine() == EngineType::Algo {
            let to = Self::live_taps(m).amounts();
            (core::mem::replace(&mut self.tap_amt, to), to)
        } else {
            self.tap_amt = [[0; 4]; 2];
            ([[0; 4]; 2], [[0; 4]; 2])
        };
        let mut rows = TapRows::new([0, 1].map(|o| from[o] != [0; 4] || to[o] != [0; 4]));

        // 1. Engine → raw oscillator output, and the tapped ops' rows.
        self.slot
            .render(output, m, live, sample_rate, ctx, &mut rows);
        // The amp gate (ADR 0110): ALGO and MODAL end by their own tail, so
        // a released note's filter may ring no louder than it; VCA routes
        // and TAPE's key gate the voice themselves.
        let gated = gain.is_none()
            && matches!(self.slot, EngineSlot::Algo(_) | EngineSlot::Modal(_))
            && !self.gate.idle(self.held);
        if gated && !self.held {
            self.gate.feed(output);
        }
        let lane = |c: FixedCol| {
            let (a, b) = (from.map(|o| o[c.index()]), to.map(|o| o[c.index()]));
            // A nonzero amount wants its op, so the rows are there.
            Some(TapLane {
                rows: rows.rows().filter(|_| a != [0; 2] || b != [0; 2])?,
                from: a.map(amount_scale),
                to: b.map(amount_scale),
            })
        };

        // 2. The FX slot before the filter, at the engine's reference. It
        // glides when no route moves its settings at audio rate: then only
        // a knob does, in steps (ADR 0117). Off, the kernels never read it
        // (the closing gate takes the per-sample path), so it isn't asked.
        let fx = self.fx.step(&m.fx, fx_on);
        let scale = m.engine().fx_scale();
        // FOLD's tap reaches it at either hook, wherever PLACE puts the fold.
        let tap = lane(FixedCol::Fx);
        let glide = !(fx_on && Self::fx_routed(mod_state));
        self.fx
            .apply(&fx, Place::Pre, output, scale, glide, tap.as_ref());

        // 3. Filter
        let mods = FilterMods {
            level_routed: mod_state
                .moves_addr(ParamAddr::new(BlockRef::Filter, FilterParams::LEVEL)),
            freq: lane(FixedCol::Freq),
            q: lane(FixedCol::Q),
            // A route, the Part's or the pad's, moves g and k at audio
            // rate; without one, only a knob's glide does.
            glide: !(mod_state.filter_routed()
                || matches!(&self.slot, EngineSlot::Drum(d) if d.moves_filter())),
            spread: if m.filter.kind().has_chip() {
                self.stab.step(stability::depth(m.filter.stability))
            } else {
                Spread::NONE
            },
            fb: Fed::new(
                core::mem::replace(&mut self.fb_last, m.filter.fb),
                m.filter.fb,
            ),
        };
        self.filter_clip = self.filter.process(output, &m.filter, sample_rate, &mods);

        // 4. The FX slot after it. FOLD's tap is live only under FOLD
        // (`live_taps`): leaving FOLD, its amount ramps out over the fade's
        // first block, as any tap amount moves.
        self.fx
            .apply(&fx, Place::Post, output, scale, glide, tap.as_ref());

        // 5. The tap-VCA, AM to ring, before the blocker: a tap correlated
        // with the signal leaves a DC, which the blocker takes.
        if let Some(l) = lane(FixedCol::Vca) {
            tap_vca(output, &l);
        }

        // 6. DC from the engine, the FX slot, the filter and the tap-VCA:
        // none reaches the VCA (ADR 0060).
        self.dc.run(output);

        // A hit's pad AMP envelope, ahead of the VCA (ADR 0269).
        if let EngineSlot::Drum(d) = &mut self.slot {
            d.amp_block(output);
        }

        if gated {
            self.gate.apply(output, self.held);
        }

        // 7. The VCA, after the blocker, with the engine's output gain,
        // ramped (never snap).
        let v = self.volume.step(m.out.volume * self.slot.out_gain());
        // The engine ended this block on a step: the VCA's own ramp takes
        // the voice to 0 over it, no work added. A ringing filter fades
        // below (private #374).
        let v = if !self.slot.is_active()
            && !self.filter.rings()
            && libm::fabsf(output[BLOCK_SIZE - 1]) * v.1 > END_STEP
        {
            (v.0, 0.0)
        } else {
            v
        };
        let (volume, dv) = (v.1, step_of(v, BLOCK_SIZE));
        // The block's last routed gain, × AMP's VEL: whether the lifetime
        // check below ends the voice through a fade.
        let mut last_gain = 0.0;
        // LPG, DECAY or STRIKE up: the gate is the VCA (ADR 0195), bank 2's
        // to judge and play; closed, or all three at 0, the VCA as ever.
        let gate = gate::through(|d| (d.run)(self, output, gain.as_ref(), (v.0, dv))).flatten();
        if let Some(g) = gate {
            last_gain = g.last.get();
        } else {
            let m = &self.played;
            match &gain {
                None => {
                    // No route: the engine decides (spec § 4). No wildcard, so a new
                    // engine can't inherit the pass-through (VA gates: private #148).
                    match &self.slot {
                        // TAPE's and VA's key ends it (`key_gates`), through the fade.
                        // DRUM's kernels carry their own decays.
                        EngineSlot::Algo(_)
                        | EngineSlot::Modal(_)
                        | EngineSlot::Tape(_)
                        | EngineSlot::Va(_)
                        | EngineSlot::Drum(_)
                        | EngineSlot::Prism(_) => {
                            // Its own envelopes shape the sound: today's expression, bit for bit.
                            if dv == 0.0 {
                                for sample in output.iter_mut() {
                                    *sample *= volume;
                                }
                            } else {
                                for (i, sample) in output.iter_mut().enumerate() {
                                    *sample *= at(v.0, dv, i);
                                }
                            }
                        }
                    }
                }
                Some(gain) => {
                    let amp = |v: Velocity| 1.0 - m.out.vca_vel + m.out.vca_vel * v.unit();
                    // into the pass-through, AMP's VEL ramps out with the
                    // routes, to the unrouted path's OUT LEVEL alone
                    let vel_to = if bypass_in {
                        1.0
                    } else {
                        amp(self.last_velocity)
                    };
                    let (was, vel) = (amp(self.vca_velocity), vel_to);
                    self.vca_velocity = self.last_velocity;
                    let k = volume * vel;
                    #[expect(clippy::manual_clamp, reason = "max/min, not clamp: NaN clamps too")]
                    if was != vel {
                        // A re-strike or steal of a sounding voice at another
                        // velocity: AMP's VEL ramps with OUT LEVEL, one ramp,
                        // never a step (private #483); a multiply a sample fewer than
                        // OUT LEVEL's ramp below, so the bill stands.
                        let r = (v.0 * was, k);
                        let (from, step) = (r.0, step_of(r, BLOCK_SIZE));
                        for (i, (sample, g)) in output.iter_mut().zip(gain).enumerate() {
                            *sample *= at(from, step, i) * g.max(0.0).min(1.0);
                        }
                    } else if dv == 0.0 {
                        for (sample, g) in output.iter_mut().zip(gain) {
                            *sample *= k * g.max(0.0).min(1.0);
                        }
                    } else {
                        for (i, (sample, g)) in output.iter_mut().zip(gain).enumerate() {
                            *sample *= at(v.0, dv, i) * vel * g.max(0.0).min(1.0);
                        }
                    }
                    #[expect(clippy::manual_clamp, reason = "max/min, not clamp: NaN clamps too")]
                    let g = gain[BLOCK_SIZE - 1].max(0.0).min(1.0);
                    last_gain = g * vel;
                }
            }
        }

        // The gate is the VCA too: a decayed LPG note ranks quiet in a steal.
        self.level = if gate.is_some() || gain.is_some() {
            (last_gain * 65_535.0) as u16
        } else {
            (crate::dsp::clampf(volume, 0.0, 1.0) * 65_535.0) as u16
        };

        // Check if done
        self.active = self.slot.is_active();
        if !self.active && self.filter.rings() {
            // The engine ended, but a self-oscillating filter rings on
            // (private #374): fade it out over this block instead of cutting it,
            // inside a steal, kill or switch fade too, which ends with the
            // engine. The next note starts it from rest (`trigger`).
            for (i, sample) in output.iter_mut().enumerate() {
                *sample *= (BLOCK_SIZE - 1 - i) as f32 / BLOCK_SIZE as f32;
            }
        }

        if self.fade > 0 {
            for sample in output.iter_mut() {
                self.fade = self.fade.saturating_sub(1);
                *sample *= f32::from(self.fade) / f32::from(Self::FADE);
            }
            if self.fade == 0 || !self.active {
                self.fade_ended(params, ctx);
            }
        }

        // A TAPE or VA note with no route into VCA ends at key up, through
        // the fade; under the gate, when it shuts.
        if self.active && self.fade == 0 && self.key_gates() && gate.is_none() && !self.held {
            self.after_fade = AfterFade::Idle;
            self.fade = Self::FADE;
        }

        // Lifetime by the VCA's routes (spec § 4), once per block: a voice
        // no routed source holds ends, through the fade if it still sounds.
        let holds = match gate {
            Some(g) => g.holds,
            None => self.vca.bits == 0 || self.vca_holds(),
        };
        if self.active && self.fade == 0 && !holds {
            if last_gain != 0.0 {
                self.after_fade = AfterFade::Idle;
                self.fade = Self::FADE;
            } else {
                // Silent, but the engine may still sound: back to fresh.
                self.reset(params, false, ctx.sym);
            }
        }
    }
}

/// ENV destination `d`'s sum under `values`, into its slot's `n`.
fn env_mod(n: &mut EnvMods, mod_state: &ModState, d: usize, values: &[f32; MAX_MOD_SOURCES]) {
    let sum = mod_state.sum_for(d, values);
    match mod_state.dest(d).param {
        EnvParams::LEVEL if mod_state.present(d) != 0 => {
            #[expect(clippy::manual_clamp, reason = "max/min, not clamp: NaN clamps too")]
            let peak = sum.max(0.0).min(1.0);
            n.level = Some(peak);
        }
        EnvParams::TIME => n.time = sum,
        EnvParams::RISE => n.slides.rise = sum,
        EnvParams::FALL => n.slides.fall = sum,
        EnvParams::SHAPE => n.slides.shape = sum,
        _ => {}
    }
}

pub mod depth;
pub mod gate;

#[cfg(test)]
mod tests;
