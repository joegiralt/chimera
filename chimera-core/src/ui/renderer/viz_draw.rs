// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::cells::{alg_pick, filter_slot, led_key, strips_key, value_text};
use super::{Frame, Renderer};
use crate::addr::{BlockRef, Op};
use crate::block::find_spec;
use crate::dsp::algo::algorithms::AlgoId;
use crate::dsp::algo::env::EnvRates;
use crate::dsp::algo::params::AlgoOpParams;
use crate::dsp::clampf;
use crate::dsp::modulator::{EnvType, HoldPos};
use crate::dsp::tape_engine::params::{TapeEngineParams, TapeMachine};
#[cfg(feature = "midi-map")]
use crate::ui::PrimeStatus;
use crate::ui::animation::AnimatedValue;
use crate::ui::audio_page;
use crate::ui::block_def::{FxFlow, SlotBinding, VizType, slot_addr};
use crate::ui::components::{self};
use crate::ui::draw;
use crate::ui::fmt::FmtBuf;
use crate::ui::hint;
use crate::ui::lfo_glyph::{self};
use crate::ui::orbit::door as orbit;
use crate::ui::page::PageLayout;
use crate::ui::region::{self};
use crate::ui::theme;
use crate::ui::view::{self, EnvKind, View};
use crate::ui::viz;
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

impl Renderer {
    /// FLT's CUTOFF and RES slots, by address (spec § UI "Vizzes read by
    /// address").
    fn filter_slots(&self, f: &Frame) -> (Option<usize>, Option<usize>) {
        use crate::params::FilterParams;
        (
            filter_slot(f, FilterParams::CUTOFF),
            filter_slot(f, FilterParams::RESONANCE),
        )
    }

    /// The curve the viz draws: SEM's at MODE's set value, eased as the
    /// knob's cell is (its stored value off the page).
    fn filter_response(&self, f: &Frame, flt: &crate::params::FilterParams) -> viz::Response {
        use crate::dsp::filter::FilterKind;
        use crate::params::FilterParams;
        if flt.kind() != FilterKind::Sem {
            return viz::Response::of_voice(flt.kind(), flt.mode(), flt.voice);
        }
        let m = filter_slot(f, FilterParams::MORPH).map_or(flt.morph, |s| self.set[s].current());
        viz::Response::sem(flt.mode(), m)
    }

    /// Where modulation has CUTOFF and RES now, against their set values:
    /// the set eased, plus the modulation's own offset (the animators'
    /// targets differ by it alone), so a knob turn alone leaves no mark.
    pub fn filter_mark(&self, f: &Frame) -> viz::ModMark {
        let (c, r) = self.filter_slots(f);
        let moved = |s: Option<usize>| {
            s.map_or((0.0, 0.0), |s| {
                let set = self.set[s].current();
                (set, set + self.anim[s].target() - self.set[s].target())
            })
        };
        let ((c, mc), (r, mr)) = (moved(c), moved(r));
        viz::ModMark::of(c, mc, r, mr)
    }

    /// The values a page's viz draws: the set ones on FLT, whose
    /// modulation is `filter_mark`'s; the modulated ones elsewhere.
    pub fn eased(&self, viz: VizType) -> &[AnimatedValue; 6] {
        if viz == VizType::FilterResponse {
            &self.set
        } else {
            &self.anim
        }
    }

    /// The FLT viz's mark key; 0 on any other page.
    pub fn mark_key(&self, f: &Frame) -> u32 {
        match (f.def.layout, f.def.viz) {
            (PageLayout::BigViz, VizType::FilterResponse) => self.filter_mark(f).key(),
            _ => 0,
        }
    }

    /// BigViz: the page's visualization with the touched value riding on it.
    pub(super) fn draw_big_viz<D>(&self, display: &mut D, f: &Frame)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let a = |i: usize| self.anim[i].current();
        match f.def.viz {
            VizType::FilterResponse => {
                let (c, r) = self.filter_slots(f);
                // A DRUM Part's curve is its selected pad's.
                let mut flt = f.parts[f.active_part.index()].sound.params.filter;
                if f.ctx.drum {
                    f.pads
                        .kit
                        .pad(f.ctx.sel_pad)
                        .sound()
                        .filter()
                        .apply(&mut flt);
                }
                let flt = &flt;
                let v = view::view(f.def, f.focus, &f.ctx);
                let buf = value_text(f, f.focus, self.set[f.focus].target());
                // KIND names a mode that has no cell: `TYPE · 4-POLE LP`.
                use core::fmt::Write;
                let mut label = FmtBuf::new();
                let kind = filter_slot(f, crate::params::FilterParams::KIND) == Some(f.focus);
                let _ = match crate::ui::filter_panel::kind_note(flt.kind()) {
                    Some(n) if kind => write!(label, "{} · {n}", v.label()),
                    _ => label.write_str(v.label()),
                };
                let readout = (v != View::Empty).then(|| (label.as_str(), buf.as_str()));
                // The solid curve is the set value; modulation is the mark.
                let at = |s: Option<usize>| s.map_or(0.0, |s| self.set[s].current());
                viz::filter(display, at(c), at(r), self.filter_response(f, flt), readout);
                self.filter_mark(f).draw(display);
                if f.clip > 0.0 {
                    draw::clip_led(display, viz::LED_X, viz::LED_Y, f.clip);
                }
            }
            VizType::Adsr => {
                let first = f.def.params.first().map(|p| p.binding);
                // A pad's AHD: ATTACK, HOLD, DECAY in A-C, DECAY's top INF.
                if let Some(SlotBinding::Param(_)) = first {
                    let (atk, dec) = (a(0).max(0.02), a(2).max(0.02));
                    let hold = a(1).max(viz::label_floor("H", atk + dec));
                    let total = atk + hold + dec;
                    let end = if a(2) >= 1.0 { 1.0 } else { 0.0 };
                    // Its top clear of the status line's PAD hint.
                    viz::envelope_from(
                        display,
                        viz::PLOT_TOP + 8,
                        &[atk / total, hold / total, dec / total],
                        &[0.0, 1.0, 1.0, end],
                        &["A", "H", "D"],
                        (f.focus < 3).then_some(f.focus),
                    );
                } else if let Some(SlotBinding::EnvPanel(s, _)) = first {
                    let addr = |id| crate::addr::ParamAddr::new(crate::addr::BlockRef::Env(s), id);
                    let at = |id| {
                        (0..f.def.params.len())
                            .find(|&i| slot_addr(f.def, i, &f.ctx) == Some(addr(id)))
                            .map(a)
                    };
                    use crate::params::EnvParams as E;
                    let p = &f.parts[f.active_part.index()].sound.params.envelopes[s.index()];
                    match f.ctx.envs[s.index()] {
                        EnvKind::A(_) => {
                            let (atk, dec, sus, rel) = (
                                at(E::ATTACK).unwrap_or(0.0).max(0.02),
                                at(E::DECAY).unwrap_or(0.0).max(0.02),
                                at(E::SUSTAIN).unwrap_or(0.0),
                                at(E::RELEASE).unwrap_or(0.0).max(0.02),
                            );
                            // H is a stage under AHDSR only, wide enough for its
                            // label even at 0.
                            let hold = if p.hold_pos == HoldPos::Ahdsr {
                                let floor = viz::label_floor("H", atk + dec + 0.3 + rel);
                                at(E::HOLD).unwrap_or(0.0).max(floor)
                            } else {
                                0.0
                            };
                            let total = atk + hold + dec + 0.3 + rel;
                            let focus = view::view(f.def, f.focus, &f.ctx).addr().map(|x| x.param);
                            let lit = match focus {
                                Some(E::ATTACK) => Some(0),
                                Some(E::HOLD) => Some(1),
                                Some(E::DECAY) => Some(2),
                                Some(E::SUSTAIN) => Some(3),
                                Some(E::RELEASE) => Some(4),
                                _ => None,
                            };
                            viz::envelope(
                                display,
                                &[
                                    atk / total,
                                    hold / total,
                                    dec / total,
                                    0.3 / total,
                                    rel / total,
                                ],
                                &[0.0, 1.0, 1.0, sus, sus, 0.0],
                                &["A", "H", "D", "S", "R"],
                                lit,
                            );
                        }
                        EnvKind::B(func) => viz::func(
                            display,
                            func,
                            at(E::RISE).unwrap_or(p.func.rise),
                            at(E::FALL).unwrap_or(p.func.fall),
                            at(E::SHAPE).unwrap_or(p.func.shape),
                        ),
                    }
                }
            }
            VizType::CompressorCurve => {
                // The key that plays: FULL while bank 2 needs an update.
                let comp = &f.fx.comp;
                let key = comp.key.in_effect(crate::comp_key::door::state()).name();
                viz::compressor(
                    display,
                    -40.0 + 40.0 * a(0),
                    comp.ratio(),
                    f.master_gr_db,
                    key,
                );
            }
            VizType::About => crate::ui::about_page::draw_viz(display, f.bank2.as_ref()),
            VizType::Prism(picture) => {
                let on = &mut crate::ui::tape_strip::On(display);
                let band = crate::ui::prism::Draw::Band(picture);
                crate::bank2::prism::draw(Some(on), f, &self.anim, band);
            }
            VizType::Orbit => orbit::orb(display, &f.orbit, f.ctx.ring),
            VizType::OrbitCircle => orbit::circle(display, &f.orbit, self.orbit_cursor.current()),
            VizType::EnvSpeed => {
                let e = &f.parts[f.active_part.index()].sound.params.envelopes;
                viz::env_speed(
                    display,
                    core::array::from_fn(|i| {
                        (e[i].env_type == EnvType::A, e[i].speed, e[i].hold_pos)
                    }),
                );
            }
            _ => {}
        }
        // Pointing (ADR 0288): its hint in the status line's place.
        if f.point().is_none()
            && let Some(status) = f.prime_status
        {
            let label = view::view(f.def, f.focus, &f.ctx).label();
            let w = components::viz_status(display, status, label);
            // Sensing sure: MIX + SEQ  DONE after the guess, where it fits.
            #[cfg(feature = "midi-map")]
            if let PrimeStatus::Learn(Some(crate::ui::learn::LearnNote::Sensing(s))) = status
                && s.sure()
                && w + 8 + crate::ui::learn::DONE_W <= theme::CONTENT_W
            {
                let x = theme::MARGIN_X + w + 8;
                hint::draw(display, crate::ui::learn::DONE, x, theme::BIGVIZ_STATUS_Y);
            }
            #[cfg(not(feature = "midi-map"))]
            let _ = w;
        } else if f.point().is_none()
            && let Some(h) = f.pickup
        {
            hint::draw(display, h, theme::MARGIN_X, theme::BIGVIZ_STATUS_Y);
        } else if let Some(h) = f
            .point()
            .or_else(|| match Self::band(f) {
                (pad, true) => Some(pad),
                (_, false) => None,
            })
            .or_else(|| Self::key_hint(f))
        {
            // Pointing's, or a pad cell's (MIX + -/+ steps the pad, and SEQ
            // + turn is fine), said where the band would, on the status
            // line's own backing (`viz_status`'s).
            draw::fill_rect(
                display,
                theme::MARGIN_X - 2,
                theme::HEADER_BOTTOM,
                hint::width_at(h, theme::TextSize::Normal) + 4,
                viz::PLOT_TOP - theme::HEADER_BOTTOM,
                theme::BG,
            );
            hint::draw(display, h, theme::MARGIN_X, theme::BIGVIZ_STATUS_Y);
        }
    }

    /// The viz band of a CellGrid page.
    pub(super) fn draw_band_viz<D>(&self, display: &mut D, f: &Frame)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        match f.def.viz {
            VizType::AudioStats => audio_page::draw_viz(display, f.audio),
            VizType::Pool => crate::ui::pool_page::draw_viz(display, f.pool),
            VizType::MixerLevels => self.mixer_levels(display, f),
            VizType::SmartEq(scope) => {
                // PRT › EQ keeps the Parts' overview and meters (ADR 0293)
                // under SMART EQ's live cuts.
                if scope == crate::ui::block_def::SmartScope::Part {
                    self.mixer_levels(display, f);
                }
                crate::ui::smart_view::paint(display, &self.smart_shown(f, scope))
            }
            VizType::EffectsFlow(FxFlow::Sends) => {
                let sends = [
                    self.anim[0].current(),
                    self.anim[1].current(),
                    self.anim[2].current(),
                ];
                viz::effects_flow(display, (f.focus < 3).then_some(f.focus), Some(sends));
            }
            VizType::EffectsFlow(FxFlow::Effect(node)) => {
                viz::effects_flow(display, Some(node as usize), None)
            }
            VizType::OrbitRhythm => orbit::rhythm(display, &f.orbit, f.ctx.ring),
            VizType::OrbitVoice => orbit::voice(display, &f.orbit, f.ctx.ring),
            VizType::OrbitNotes => orbit::notes(display, &f.orbit, f.ctx.ring),
            VizType::OrbitChords => orbit::chords(display, &f.orbit),
            VizType::OrbitScenes => orbit::scenes(display, &f.orbit),
            VizType::AlgoDiagram => {
                let algo = f.parts[f.active_part.index()].sound.params.algo();
                let morph = crate::addr::ParamAddr::new(
                    crate::addr::BlockRef::Algo,
                    crate::dsp::algo::params::AlgoParams::MORPH,
                );
                // The ALG page's MORPH as it glides; FBK's has none: the
                // stored one.
                let morph = (0..f.def.params.len())
                    .find(|&i| slot_addr(f.def, i, &f.ctx) == Some(morph))
                    .map_or(f32::from(algo.morph) / 127.0, |slot| {
                        self.anim[slot].current()
                    });
                let (a, b) = (algo.algs().0.algorithm(), algo.algs().1.algorithm());
                // Picking ALG A or B shows that algorithm itself (ADR 0153),
                // even a refused, held one; else A moving to B with MORPH.
                if let Some((is_b, held)) = alg_pick(f) {
                    let own = if is_b { b } else { a };
                    let shown = held.map_or(own, |c| AlgoId::clamped(c).algorithm());
                    viz::algo_diagram(display, shown, shown, 0.0, algo);
                } else {
                    viz::algo_diagram(display, a, b, morph, algo);
                }
            }
            VizType::Strip => {
                let (model, p) = self.strip_params(f);
                crate::ui::tape_strip::draw_strip(
                    display,
                    f.strip,
                    model,
                    &p,
                    f.heads,
                    theme::VIZ_LEFT,
                    crate::ui::tape_strip::Y,
                );
            }
            VizType::OpEnv => {
                if let Some((rates, lit)) = self.op_env(f) {
                    let (widths, heights) = viz::op_env(rates);
                    let top = viz::BAND_PLOT_TOP;
                    viz::envelope_from(display, top, &widths, &heights, &viz::OP_ENV_LABELS, lit);
                }
            }
            // Bank 2's: closed, no band.
            VizType::OpPage(op) => {
                if let Some((rates, inset, _)) = Self::op_band(f, op) {
                    crate::ui::op_page::draw_band(display, rates, inset);
                }
            }
            VizType::Lfo(s) => {
                let w = self.lfo_wave(f, s);
                lfo_glyph::draw_scope(display, &w, lfo_glyph::Dot::of(&w, f.lfo));
            }
            VizType::Pads => crate::ui::kit_band::draw(display, &f.pads),
            VizType::Prism(picture) => {
                let on = &mut crate::ui::tape_strip::On(display);
                crate::bank2::prism::draw(
                    Some(on),
                    f,
                    &self.anim,
                    crate::ui::prism::Draw::Band(picture),
                );
            }
            VizType::FxCurve => {
                use crate::dsp::voice_fx::{look, params::Place};
                let fx = &f.parts[f.active_part.index()].sound.params.fx;
                // The set pots (ADR 0152). Bank 2's: closed, no band.
                let mut rows = [[0; look::COLS]; 2];
                if !look::trace(fx.ty(), fx.pots, &mut rows) {
                    return;
                }
                // The node before FLT on this chain: VA, OSC, DECK, EXC...
                let source = f.map.map_or("SRC", |(chain, at)| {
                    chain
                        .block_at((at.node() as usize).saturating_sub(1))
                        .map_or("SRC", |b| b.map.unwrap_or(b.def.short))
                });
                viz::fx_strip(display, source, fx.place == Place::Post, 128);
                viz::fx_curve(display, 168, &rows);
            }
            // PIT's corner rides the scope (ADR 0201): empty off PIT.
            _ => {
                viz::live_output(display, f.scope);
                crate::ui::pit_tuner::paint(display, f.tuner);
            }
        }
    }

    /// An OP page's operator: its stored envelope, its kind's inset and
    /// their key.
    fn op_band(frame: &Frame, op: Op) -> Option<(EnvRates, crate::ui::op_page::Inset, u32)> {
        let algo = frame.parts[frame.active_part.index()].sound.params.algo();
        crate::ui::op_page::Inset::look(algo, frame.formant, op)
    }

    /// The active Part's machine and its TAPE params, this page's as its
    /// slots glide: the strip never snaps. The machine is the Part's.
    fn strip_params(&self, f: &Frame) -> (TapeMachine, TapeEngineParams) {
        let t = *f.parts[f.active_part.index()].sound.params.tape();
        let mut p = t;
        for (i, anim) in self.anim.iter().enumerate().take(f.def.params.len()) {
            let Some(a) = slot_addr(f.def, i, &f.ctx).filter(|a| a.block == BlockRef::TapeEngine)
            else {
                continue;
            };
            if let Some(s) = find_spec(a.block.specs(), a.param) {
                let v = s.min + anim.current() * (s.max - s.min);
                crate::block::Block::set(&mut p, a.param, v);
            }
        }
        p.machine = t.machine;
        (t.machine, p)
    }

    /// The focused operator's envelope rates, this page's from its animated
    /// slot (to the nearest step), and the stage that rate edits.
    fn op_env(&self, f: &Frame) -> Option<(EnvRates, Option<usize>)> {
        use AlgoOpParams as P;
        let addr = slot_addr(f.def, f.focus, &f.ctx)?;
        let BlockRef::AlgoOp(op) = addr.block else {
            return None;
        };
        let spec = find_spec(addr.block.specs(), addr.param)?;
        let v =
            spec.quantize(spec.min + self.anim[f.focus].current() * (spec.max - spec.min)) as u8;
        let mut r = f.parts[f.active_part.index()].sound.params.algo().ops[op.index()].rates();
        let (field, lit) = match addr.param {
            P::AR => (&mut r.ar, 0),
            P::D1R => (&mut r.d1r, 1),
            P::D1L => (&mut r.d1l, 1),
            P::D2R => (&mut r.d2r, 2),
            P::RR => (&mut r.rr, 3),
            _ => return Some((r, None)),
        };
        *field = v;
        Some((r, Some(lit)))
    }

    /// The Parts' overview with each one's live meter and key mark beside
    /// it (ADR 0293).
    fn mixer_levels<D>(&self, display: &mut D, f: &Frame)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        viz::parts_overview(display, &self.strips(f), f.active_part.index());
        let on = &mut crate::ui::tape_strip::On(display);
        crate::bank2::ui_door(|u| u.meters(crate::ui::part_meter::Ask::Paint(on, f.meters)));
    }

    /// SMART EQ's band (ADR 0296): PRT › EQ's Part, or every Part and the
    /// reverb's return on MST › LVL, whose cell F is the return's role.
    fn smart_shown(
        &self,
        f: &Frame,
        scope: crate::ui::block_def::SmartScope,
    ) -> crate::ui::smart_view::Shown {
        use crate::part_eq::smart::Role;
        use crate::ui::block_def::SmartScope;
        use crate::ui::smart_view::{Shown, Shows};
        let roles = core::array::from_fn(|p| f.parts[p].mix.role);
        match scope {
            SmartScope::Part => Shown::now(
                Shows::Part(f.active_part),
                roles,
                crate::dsp::reverb::WASH_ROLE,
            ),
            SmartScope::All => {
                let span = (Role::ALL.len() - 1) as f32;
                let wash = Role::from_f32(
                    self.anim[crate::ui::block_def::LevelCell::WashRole.slot()].current() * span
                        + 0.5,
                );
                Shown::now(Shows::All(f.active_part), roles, wash)
            }
        }
    }

    /// Level and pan of every Part; the edited one from its animated LEVEL
    /// and PAN slots so it lerps like the cells.
    fn strips(&self, f: &Frame) -> [viz::Strip; crate::hw::MAX_PARTS] {
        let slot = |id| {
            let addr = crate::addr::ParamAddr::new(crate::addr::BlockRef::Part, id);
            (0..f.def.params.len()).find(|&i| slot_addr(f.def, i, &f.ctx) == Some(addr))
        };
        let (level, pan) = (
            slot(crate::part::PartParams::LEVEL),
            slot(crate::part::PartParams::PAN),
        );
        core::array::from_fn(|i| {
            let mix = &f.parts[i].mix;
            let mut s = viz::Strip {
                level: mix.level,
                pan: mix.pan,
            };
            if i == f.active_part.index() {
                if let Some(l) = level {
                    s.level = self.anim[l].current();
                }
                if let Some(p) = pan {
                    s.pan = self.anim[p].current() * 2.0 - 1.0;
                }
            }
            s
        })
    }

    // ── BlockDef-based full render ─────────────────────────────────────

    /// What the page's viz is drawn from, for dirty tracking: the slot
    /// values it reads (quantized) and a fingerprint of outside data.
    pub fn viz_inputs(&self, f: &Frame) -> ([u16; 6], u32) {
        // A tone page's picture keys itself, in either band.
        if let VizType::Prism(picture) = f.def.viz {
            let band = crate::ui::prism::Draw::Band(picture);
            let key = crate::bank2::prism::draw(None, f, &self.anim, band);
            return (region::quantize_values(&self.anim), key);
        }
        match f.def.layout {
            PageLayout::CellGrid => match f.def.viz {
                VizType::AudioStats => ([0; 6], audio_page::viz_key(f.audio)),
                VizType::Pool => ([0; 6], crate::ui::pool_page::viz_key(f.pool)),
                VizType::MixerLevels => (
                    region::quantize_values(&self.anim),
                    strips_key(&self.strips(f), f.active_part.index()) ^ f.meters.key(),
                ),
                VizType::EffectsFlow(_) => (region::quantize_values(&self.anim), f.focus as u32),
                VizType::SmartEq(scope) => {
                    let cuts = self.smart_shown(f, scope).key();
                    match scope {
                        crate::ui::block_def::SmartScope::Part => (
                            region::quantize_values(&self.anim),
                            strips_key(&self.strips(f), f.active_part.index())
                                ^ f.meters.key()
                                ^ cuts.rotate_left(3),
                        ),
                        crate::ui::block_def::SmartScope::All => ([0; 6], cuts),
                    }
                }
                VizType::AlgoDiagram => {
                    let algo = f.parts[f.active_part.index()].sound.params.algo();
                    let q = region::quantize_values(&self.anim);
                    // The picked cell and its held code move the band too.
                    let pick = alg_pick(f).map_or(0, |(is_b, held)| {
                        let side = u32::from(is_b) + 1;
                        side | u32::from(held.map_or(0, |c| c + 1)) << 2
                    });
                    // Each operator's FDBK moves its loop (ADR 0298); FBK's
                    // page reads the stored MORPH.
                    let mut drawn = [u32::from(algo.morph); crate::dsp::algo::plan::OPS + 1];
                    for (d, o) in drawn.iter_mut().zip(&algo.ops) {
                        *d = u32::from(o.feedback.get());
                    }
                    let key =
                        pick << 16 | (algo.algs().0.get() as u32) << 8 | algo.algs().1.get() as u32;
                    ([0, 0, q[2], 0, 0, 0], region::fold_keys(key.into(), &drawn))
                }
                // ORBIT's own key: `orbit_viz_key`.
                VizType::OrbitRhythm
                | VizType::OrbitVoice
                | VizType::OrbitNotes
                | VizType::OrbitChords
                | VizType::OrbitScenes => ([0; 6], 0),
                VizType::Strip => {
                    let (model, p) = self.strip_params(f);
                    let key = crate::ui::tape_strip::key(f.strip, model, &p, f.heads);
                    (region::quantize_values(&self.anim), key)
                }
                VizType::OpEnv => {
                    // AR D1R D2R 5 bits, D1L RR 4, the lit stage 3.
                    let key = self.op_env(f).map_or(0, |(r, lit)| {
                        (r.ar as u32) << 23
                            | (r.d1r as u32) << 18
                            | (r.d2r as u32) << 13
                            | (r.d1l as u32) << 9
                            | (r.rr as u32) << 5
                            | lit.map_or(7, |l| l as u32)
                    });
                    ([0; 6], key)
                }
                VizType::OpPage(op) => ([0; 6], Self::op_band(f, op).map_or(0, |band| band.2)),
                // The curve's own steps; the playhead is `lfo_dot`'s.
                VizType::Lfo(s) => ([0; 6], self.lfo_wave(f, s).curve_key()),
                VizType::FxCurve => {
                    let fx = &f.parts[f.active_part.index()].sound.params.fx;
                    let bits = fx.pots.map(f32::to_bits);
                    let tp = (fx.ty() as u32) << 1 | fx.place as u32;
                    ([0; 6], region::fold_keys(tp.into(), &bits))
                }
                VizType::Pads => ([0; 6], crate::ui::kit_band::key(&f.pads)),
                // PIT's corner's key is 0 off PIT.
                _ => ([0; 6], viz::live_key(f.scope) ^ f.tuner.key),
            },
            PageLayout::BigViz => {
                // The GR meter redraws every 0.25 dB; ABOUT on bank 2's word.
                let gr = match f.def.viz {
                    VizType::CompressorCurve => {
                        (clampf(f.master_gr_db, 0.0, viz::GR_RANGE_DB) * 4.0) as u32
                    }
                    VizType::About => f.bank2.map_or(0, |b| 1 + b.is_open() as u32),
                    _ => 0,
                };
                let live = f.focus as u32 | gr << 8 | led_key(f) << 16;
                // The readout's text follows the target, not the eased value.
                // FLT's curve is the set value: its modulation is `filter_mark`.
                // The curve and the readout riding it move by less than a
                // quantum as CUTOFF and RES ease in: key their exact values.
                let (c, r) = match f.def.viz {
                    VizType::FilterResponse => self.filter_slots(f),
                    _ => (None, None),
                };
                let exact = |s: Option<usize>| s.map_or(0, |s| self.set[s].current().to_bits());
                (
                    region::quantize_values(self.eased(f.def.viz)),
                    region::fold_keys(
                        live.into(),
                        &[self.text_key(f, f.focus), exact(c), exact(r)],
                    ),
                )
            }
            PageLayout::Matrix => ([0; 6], 0),
        }
    }
}
