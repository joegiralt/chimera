// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::Voice;
use super::gate;
use crate::MidiNote;
use crate::addr::{BlockRef, ParamAddr};
use crate::dsp::algo::engine::{AlgoEngine, SpanReach};
use crate::dsp::algo::kinds::OpKind;
use crate::dsp::algo::params::AlgoOpParams;
use crate::dsp::algo::plan::OPS;
use crate::dsp::drum::sound::{KitBill, PartBill};
use crate::dsp::engines::{EngineSlot, SlotKind};
use crate::dsp::fast_exp2;
use crate::dsp::filter::stability::STAB_COST;
use crate::dsp::filter::{FB_COST, FILTER_LEVEL_COST, FilterKind, K2040Voice};
use crate::dsp::knobs::Gliding;
use crate::dsp::lpg::LPG_COST;
use crate::dsp::modal::ModalEngine;
use crate::dsp::va::{VaEngine, VaMode};
use crate::dsp::voice_fx::params::{FxType, VoiceFxParams};
use crate::hw::Cost;
use crate::modulation::{FixedCol, ModRouting, ModState};
use crate::params::{EngineType, FilterParams, OutParams, ParamSnapshot};
use crate::taps::{
    TAP_CAPTURE_COST, TAP_FOLD_COST, TAP_SHAPE_COST, TAP_VCA_COST, TapOp, TapRoutes,
};

impl Voice {
    /// The credits (ADR 0404) a voice of `params` gets back on its bill
    /// while its Part's knobs glide: the stage runs until they land (ADR
    /// 0112). None with the door closed, where none was taken. Inlined
    /// into bank 2's `passing_in`.
    #[inline(always)]
    pub fn withheld_credit(
        params: &ParamSnapshot,
        mods: &ModState,
        gliding: crate::dsp::knobs::Gliding,
    ) -> Cost {
        gate::through(|_| gate::kern::withheld(params, mods, gliding)).unwrap_or(Cost::ZERO)
    }

    /// What a voice of `p` bills under the bill its start was fitted over
    /// (ADR 0366): the credits (ADR 0404) and, on VA, its MODE's climb to
    /// the top band (ADR 0405; the note's own band is admission's, not
    /// the bookings'). Bank 2's `onset_in` books it with the bill; inlined
    /// there, as the credits are bank 2's.
    #[inline(always)]
    pub fn start_slack(params: &ParamSnapshot, mods: &ModState) -> Cost {
        let climb = match params.engine() {
            EngineType::Va => VaEngine::climb_top(params.va().mode),
            EngineType::Algo
            | EngineType::Modal
            | EngineType::Tape
            | EngineType::Drum
            | EngineType::Prism => Cost::ZERO,
        };
        // No credit was taken with the door closed.
        climb + gate::through(|_| gate::kern::credited(params, mods)).unwrap_or(Cost::ZERO)
    }
}

impl Voice {
    /// Cycles/sample of a voice playing `p` under `mods`.
    pub fn cost(p: &ParamSnapshot, mods: &ModState) -> Cost {
        let bill = EngineSlot::cost(p, mods)
            + Self::cost_with(p, mods, Self::filter_cost(p, mods), Cost::ZERO);
        // The VCA's gate (ADR 0195) and the chain's credits (ADR 0404),
        // bank 2's: neither with its door closed.
        gate::through(|door| (door.cost)(p, mods, bill)).unwrap_or(bill)
    }

    /// `cost` past its engine, with its filter's and gate's bills given.
    fn cost_with(p: &ParamSnapshot, mods: &ModState, filter: Cost, gate: Cost) -> Cost {
        Self::CHAIN_COST
            + filter
            + ModRouting::cost(p, mods)
            + Self::fx_cost(p, mods)
            + Self::tap_cost(p)
            + gate
    }

    /// `cost` of a DRUM hit (ADR 0269), the pads' FILTER and AMP in the
    /// Sound's place: the filter at the costliest shape its kit's pads
    /// play (a pad route moving its path once; the Sound's own before the
    /// first publish), the gate while a pad's or a Part route's runs it,
    /// plus the costliest pad's AMP and routes, beside its kernel at the
    /// kit's costliest machine (`PartBill::hit` bills one hit's own).
    pub fn drum_cost(p: &ParamSnapshot, mods: &ModState, kit: KitBill) -> PartBill {
        let t = FilterTerms::of(p, mods);
        let own = t.bill(p.filter.kind(), p.filter.voice, false);
        // A pad's shape has no MODE or CUTOFF: the Part's CUTOFF route or
        // any of the pad's may sweep LP4's open top.
        let freq = mods.fixed_moves(FixedCol::Freq);
        let filter = kit
            .shapes()
            .map(|(f, moves)| t.bill(f.kind(), f.voice(), freq || moves))
            .max()
            .unwrap_or(own);
        let routed = [OutParams::LPG, OutParams::DECAY, OutParams::STRIKE]
            .iter()
            .any(|&id| mods.moves_addr(ParamAddr::new(BlockRef::Out, id)));
        let gate = match gate::through(|_| ()) {
            Some(()) if kit.gated() || routed => LPG_COST,
            _ => Cost::ZERO,
        };
        let rest = Self::cost_with(p, mods, filter, gate) + kit.mods();
        PartBill::new(rest, kit.kernel())
    }

    /// The filter as `p` and `mods` run it: the steady bill, the moving
    /// path once if a CUTOFF or RES route or (on ALGO) a FREQ or Q tap
    /// moves it, `TapShape::apply` once for those taps, CLEAN LP4's open
    /// top under them, FB or a CUTOFF route, and LEVEL's clipper while it
    /// can open (stored over ½, or routed). A clipper still running after
    /// LEVEL comes back is `held_level_extra`'s.
    pub fn filter_cost(p: &ParamSnapshot, mods: &ModState) -> Cost {
        FilterTerms::of(p, mods).bill(p.filter.kind(), p.filter.voice, false)
    }

    /// A CUTOFF route can sweep LP4 into its open top (ADR 0371): bank
    /// 2's answer, as the band is; none while the door is closed.
    #[inline(never)]
    pub fn sweeps_open_top(params: &ParamSnapshot, mods: &ModState) -> bool {
        crate::dsp::filter::fed::through(|door| (door.sweeps)(params, mods)).unwrap_or(false)
    }

    /// What a Part's gliding knobs add to a voice playing `p` (ADR 0117): a
    /// glide steps the filter's and the FX slot's coefficients a few times a
    /// block, each step on the steady loop, over the steady bill. Nothing
    /// for a path a route or tap already bills moving. Admission counts it;
    /// shedding doesn't.
    pub fn glide_extra(p: &ParamSnapshot, mods: &ModState, g: Gliding) -> Cost {
        Self::glide_with(p, mods, g, p.filter.kind().glide_cost())
    }

    /// `glide_extra` of a DRUM hit: the filter's glide at the costliest of
    /// its kit's pads' kinds, the Sound's own (masked once a kit is read)
    /// only before the first publish, as `drum_cost` (private #962).
    pub fn drum_glide_extra(p: &ParamSnapshot, mods: &ModState, g: Gliding, kit: KitBill) -> Cost {
        let glide = kit
            .shapes()
            .map(|(f, _)| f.kind().glide_cost())
            .max()
            .unwrap_or(p.filter.kind().glide_cost());
        Self::glide_with(p, mods, g, glide)
    }

    fn glide_with(p: &ParamSnapshot, mods: &ModState, g: Gliding, glide: Cost) -> Cost {
        if g == Gliding::default() {
            return Cost::ZERO;
        }
        let algo = p.engine() == EngineType::Algo;
        let taps = |c| algo && p.taps.moving(c);
        let filter_moves = taps(FixedCol::Freq)
            || taps(FixedCol::Q)
            || Self::fb_runs(p, mods)
            || mods.fixed_moves(FixedCol::Freq)
            || mods.fixed_moves(FixedCol::Q);
        let when = |on: bool, c: Cost| if on { c } else { Cost::ZERO };
        let fx = g.fx && Self::fx_runs(p, mods) && !Self::fx_ramps(p, mods);
        when(g.filter && !filter_moves, glide) + when(fx, p.fx.ty().glide_cost())
    }

    /// STABILITY stored below 1 or routed: it spreads a kind with a chip
    /// (`FilterKind::has_chip`).
    fn stab_set(p: &ParamSnapshot, mods: &ModState) -> bool {
        p.filter.stability < 1.0
            || mods.moves_addr(ParamAddr::new(BlockRef::Filter, FilterParams::STAB))
    }

    /// FB runs: stored off 0, or routed (ADR 0190). It runs the filter's
    /// moving path.
    fn fb_runs(p: &ParamSnapshot, mods: &ModState) -> bool {
        p.filter.fb != 0.0 || mods.moves_addr(ParamAddr::new(BlockRef::Filter, FilterParams::FB))
    }

    /// No route, FB or (on ALGO) tap moves the filter's `g` or `k`: only
    /// a knob does, as `FilterMods::glide` and `OpenTop::call` read it.
    /// Inlined into the bill's credits, bank 2's.
    #[inline(always)]
    pub(super) fn filter_still(params: &ParamSnapshot, mods: &ModState) -> bool {
        let tapped = params.engine() == EngineType::Algo
            && (params.taps.moving(FixedCol::Freq) || params.taps.moving(FixedCol::Q));
        !(tapped || Self::fb_runs(params, mods) || mods.filter_routed())
    }

    /// LEVEL's gate can open: stored over ½, or routed.
    fn level_may_open(p: &ParamSnapshot, mods: &ModState) -> bool {
        p.filter.level > 0.5
            || mods.moves_addr(ParamAddr::new(BlockRef::Filter, FilterParams::LEVEL))
    }

    /// The taps the filter and the FX slot don't bill (on ALGO only): the
    /// tap-VCA once, and each wanted op's capture.
    fn tap_cost(p: &ParamSnapshot) -> Cost {
        if p.engine() != EngineType::Algo {
            return Cost::ZERO;
        }
        let vca = if p.taps.moving(FixedCol::Vca) {
            TAP_VCA_COST
        } else {
            Cost::ZERO
        };
        Self::live_taps(p)
            .wanted()
            .into_iter()
            .filter(|&w| w)
            .fold(vca, |c, _| c + TAP_CAPTURE_COST)
    }

    /// LEVEL's clipper still running (the ease landing on ½, then the
    /// fade) where `p` and `mods` no longer bill it: what the voice adds.
    pub fn held_level_extra(&self, p: &ParamSnapshot, mods: &ModState) -> Cost {
        if self.filter_level_running() && !Self::level_may_open(p, mods) {
            FILTER_LEVEL_COST
        } else {
            Cost::ZERO
        }
    }

    /// ALGO ops still running where the stored LEVELs no longer bill them
    /// (a LEVEL gliding to 0, ADR 0112): what the voice adds, until the
    /// glide lands.
    pub fn held_ops_extra(&self, p: &ParamSnapshot, mods: &ModState) -> Cost {
        let Some(run) = self.slot.algo_running() else {
            return Cost::ZERO;
        };
        let routed = mods.algo_levels_routed();
        let billed: [bool; OPS] = core::array::from_fn(|i| routed[i] || p.algo().ops[i].level > 0);
        if (0..OPS).all(|i| !run[i] || billed[i]) {
            return Cost::ZERO;
        }
        let live = core::array::from_fn(|i| routed[i] || run[i]);
        Cost(
            AlgoEngine::cost(p.algo(), &live)
                .0
                .saturating_sub(AlgoEngine::cost(p.algo(), &routed).0),
        )
    }

    /// A formant voice past the C8 grain clock the FRMT terms cover: the
    /// spans its reachable pitch adds (`HighNote`).
    pub fn high_note_extra(
        p: &ParamSnapshot,
        mods: &ModState,
        bend: u8,
        tune_cents: i8,
        note: MidiNote,
        slide: f32,
    ) -> Cost {
        HighNote::of(p, mods, bend, tune_cents).map_or(Cost::ZERO, |h| h.extra(note, slide))
    }

    /// An Algo voice's formant and noise operators' last `(fc, bw_eff)`.
    pub fn formant_view(&self) -> Option<crate::dsp::algo::engine::FormantView> {
        match &self.slot {
            EngineSlot::Algo(a) => Some(a.formant_view()),
            _ => None,
        }
    }

    /// A glide steal's ratio now on an Algo or VA voice (`HighNote` bills
    /// its reach), 1 otherwise.
    pub fn algo_slide(&self) -> f32 {
        match &self.slot {
            EngineSlot::Algo(a) => a.slide(),
            EngineSlot::Va(va) => va.slide(),
            _ => 1.0,
        }
    }

    /// What this voice's sounding note costs over `p`'s stored model
    /// (private #183): Modal's MODE and MODES and TAPE's MODEL are fixed per note,
    /// so an edit under a sounding voice is billed at the costlier of the
    /// two; so is an ALGO operator's SKIRT (`held_skirt_extra`).
    pub fn held_model_extra(&self, p: &ParamSnapshot) -> Cost {
        if let EngineSlot::Algo(a) = &self.slot {
            return a.held_skirt_extra(p.algo());
        }
        // VA's reach is billed on the stored MODE (`HighNote`): a note
        // still playing another MODE is billed that one's top voice.
        if let EngineSlot::Va(va) = &self.slot
            && va.mode() != p.va().mode
        {
            return va.playing_cost().map_or(Cost::ZERO, |_| {
                Cost(
                    VaEngine::top_cost(va.mode())
                        .0
                        .saturating_sub(self.slot.model_cost(p).0),
                )
            });
        }
        self.slot.playing_cost().map_or(Cost::ZERO, |held| {
            Cost(held.0.saturating_sub(self.slot.model_cost(p).0))
        })
    }

    /// What a held MODAL note restarting on `params`' MODE adds (ADR 0400,
    /// private #835): `ModalEngine::RESTART` while its slot plays another
    /// model, nothing else. Inlined into its one caller, bank 2's.
    #[inline(always)]
    pub fn modal_restart_extra(&self, params: &ParamSnapshot) -> Cost {
        match (self.slot.kind(), SlotKind::of(params)) {
            (SlotKind::Modal(held), SlotKind::Modal(set))
                if held != set && self.active && self.held =>
            {
                ModalEngine::RESTART
            }
            _ => Cost::ZERO,
        }
    }

    /// The taps the voice plays: an FX tap acts only on FOLD; under any
    /// other type it is dimmed, unplayed and unbilled.
    pub(super) fn live_taps(p: &ParamSnapshot) -> TapRoutes {
        let mut t = p.taps;
        if p.fx.ty() != FxType::Fold {
            for op in TapOp::ALL {
                t.clear(op, FixedCol::Fx);
            }
        }
        t
    }

    /// FOLD's tap moves P1 (on ALGO only).
    fn fx_tapped(p: &ParamSnapshot) -> bool {
        p.engine() == EngineType::Algo && p.fx.ty() == FxType::Fold && p.taps.moving(FixedCol::Fx)
    }

    /// Whether the FX slot runs: its type's `runs`, `moved` by a route of
    /// nonzero amount on P1 or FOLD's tap. The bill and the slot's gate
    /// read the same answer.
    pub fn fx_runs(p: &ParamSnapshot, mods: &ModState) -> bool {
        let moved = mods.fixed_moves(FixedCol::Fx) || Self::fx_tapped(p);
        p.fx.ty().runs(p.fx.pots[0], moved)
    }

    /// A route moves one of the slot's P1–P3 or MIX at audio rate.
    pub(super) fn fx_routed(mods: &ModState) -> bool {
        use VoiceFxParams as X;
        [X::P1, X::P2, X::P3, X::MIX]
            .iter()
            .any(|&q| mods.moves_addr(ParamAddr::new(BlockRef::VoiceFx, q)))
    }

    /// The slot ramps every block: a route on its pots or MIX, or FOLD's tap.
    fn fx_ramps(p: &ParamSnapshot, mods: &ModState) -> bool {
        Self::fx_routed(mods) || Self::fx_tapped(p)
    }

    /// The FX slot as it runs: its type's cost, its ramp while it ramps,
    /// and FOLD's tapped loop.
    fn fx_cost(p: &ParamSnapshot, mods: &ModState) -> Cost {
        if !Self::fx_runs(p, mods) {
            return Cost::ZERO;
        }
        let t = p.fx.ty();
        let when = |on: bool, c: Cost| if on { c } else { Cost::ZERO };
        t.cost()
            + when(Self::fx_ramps(p, mods), t.ramp_cost())
            + when(Self::fx_tapped(p), TAP_FOLD_COST)
    }
}

/// A formant Sound's reach past the C8 grain clock (`AlgoEngine::
/// high_note_extra`), less the note: a Part's, taken once a block (its
/// route scans); each voice's extra is then a `fast_exp2` and a span count
/// an operator (ADR 0131's fixed work).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HighNote {
    /// Semitones over the note from A4: TRNSP, the PITCH offset, TUNING
    /// (up only), the bend's range and every PITCH route at full swing;
    /// on VA its higher oscillator's CRSE and FINE too.
    st: f32,
    reach: Reach,
}

/// What a voice's reach is billed by.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reach {
    /// A formant Sound's spans past the C8 grain clock (ADR 0131).
    Formant(SpanReach),
    /// VA's MODE, whose voices cost more as they climb (ADR 0405).
    Va(VaMode),
    /// The same with a route into an oscillator's CRSE or FINE: the top
    /// band at any note.
    VaAnywhere(VaMode),
}

impl HighNote {
    /// Recost's reach on a formant Part, once a block on its first voice,
    /// ADR 0056's count on the bench-algo ELF (2026-10-13): `of` 483
    /// instructions and 9 divides at six FRMTs, `pitch_reach`'s two scans
    /// and swings and both `algo_routed` scans, 16 dests at 109 at most,
    /// 8 sources at 23 twice: ~2,700 instructions, 9 divides, 4,445 cycles
    /// a block: 69.5, rounded up.
    pub const PART_COST: Cost = Cost(70);

    /// Each formant voice's `extra`: 206 instructions and 7 divides at six
    /// FRMTs, ~215 with recost's glue, 430 cycles a block: 6.7, rounded up.
    pub const VOICE_COST: Cost = Cost(7);

    /// `None`: no FRMT to bill.
    #[inline(never)]
    pub fn of(p: &ParamSnapshot, mods: &ModState, bend: u8, tune_cents: i8) -> Option<HighNote> {
        let formant =
            p.engine() == EngineType::Algo && p.algo().kinds().all().contains(&OpKind::Formant);
        if !formant && p.engine() != EngineType::Va {
            return None;
        }
        let st = p.pitch.semitones()
            + f32::from(tune_cents.max(0)) / 100.0
            + f32::from(bend)
            + crate::dsp::engines::pitch_reach(mods) / 100.0
            - 69.0;
        if !formant {
            let mode = p.va().mode;
            return Some(match VaEngine::tuned_up(p.va(), mods) {
                Some(up) => HighNote {
                    st: st + up,
                    reach: Reach::Va(mode),
                },
                None => HighNote {
                    st,
                    reach: Reach::VaAnywhere(mode),
                },
            });
        }
        let fine_top = mods.algo_routed(&[AlgoOpParams::FINE]);
        Some(HighNote {
            st: st + f32::from(p.algo().transpose),
            reach: Reach::Formant(SpanReach::of(
                p.algo(),
                &mods.algo_levels_routed(),
                &fine_top,
            )),
        })
    }

    /// A voice at `note`, gliding from `slide` (its ratio, 1 at rest).
    /// The reach with its key `up` semitones sharp in the Part's tuning
    /// table (Scala, MTS); a flat key reaches no higher.
    #[must_use]
    pub fn tuned(self, up: f32) -> HighNote {
        HighNote {
            st: self.st + up.max(0.0),
            ..self
        }
    }

    pub fn extra(&self, note: MidiNote, slide: f32) -> Cost {
        let st = f32::from(note.get()) + self.st;
        let top_hz = 440.0 * fast_exp2(st / 12.0) * slide.max(1.0);
        match self.reach {
            Reach::Formant(spans) => spans.extra(top_hz),
            Reach::Va(mode) => VaEngine::climbed(mode, crate::dsp::Hz::new(top_hz)),
            Reach::VaAnywhere(mode) => VaEngine::climb_top(mode),
        }
    }

    /// What a voice at `note` is billed for the reach: its `extra`, and
    /// for a formant Sound recost's own work, `VOICE_COST` and on the
    /// Part's `first` voice `PART_COST` (VA's low bill holds its own).
    pub fn bill(&self, note: MidiNote, slide: f32, first: bool) -> Cost {
        let work = match self.reach {
            Reach::Formant(_) if first => Self::VOICE_COST + Self::PART_COST,
            Reach::Formant(_) => Self::VOICE_COST,
            Reach::Va(_) | Reach::VaAnywhere(_) => Cost::ZERO,
        };
        self.extra(note, slide) + work
    }
}

/// `Voice::filter_cost`'s kind-free terms, worked out once: a filter of
/// any shape billed from them (`bill`), a DRUM kit's pads each theirs.
struct FilterTerms {
    stab: bool,
    fb: bool,
    moving: bool,
    shaped: bool,
    /// A CUTOFF route can sweep the Sound's LP4 into its open top.
    sweeps: bool,
    level: bool,
}

impl FilterTerms {
    fn of(p: &ParamSnapshot, mods: &ModState) -> FilterTerms {
        let algo = p.engine() == EngineType::Algo;
        let shaped = algo && (p.taps.moving(FixedCol::Freq) || p.taps.moving(FixedCol::Q));
        let fb = Voice::fb_runs(p, mods);
        FilterTerms {
            stab: Voice::stab_set(p, mods),
            fb,
            moving: shaped
                || fb
                || mods.fixed_moves(FixedCol::Freq)
                || mods.fixed_moves(FixedCol::Q),
            shaped,
            sweeps: Voice::sweeps_open_top(p, mods),
            level: Voice::level_may_open(p, mods),
        }
    }

    /// The filter as `kind` (`voice` on the 2040), its moving path once
    /// for these terms' or a pad route's (`moves`) move, and CLEAN's open
    /// top once under FB, a tap or a route that sweeps into it (a pad's
    /// any move, its MODE and CUTOFF unknown here).
    fn bill(&self, kind: FilterKind, voice: K2040Voice, moves: bool) -> Cost {
        let when = |on: bool, c: Cost| if on { c } else { Cost::ZERO };
        kind.cost(voice)
            + when(self.stab && kind.has_chip(), STAB_COST)
            + when(self.fb, FB_COST)
            + when(self.moving || moves, kind.move_cost())
            + when(self.shaped, TAP_SHAPE_COST)
            + when(
                self.fb || self.shaped || self.sweeps || moves,
                kind.open_cost(),
            )
            + when(self.level, kind.level_cost())
    }
}
