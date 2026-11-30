// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::chorus::ChorusMode;
use crate::dsp::reverb::ReverbType;
use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::geometry::{Point, Size};
use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::primitives::{PrimitiveStyle, Rectangle, StyledDrawable};

use crate::addr::{BlockRead, BlockRef, Op, ParamAddr};
use crate::dsp::modulator::LfoSlot;
use crate::dsp::va::osc::{Morph, Unit};
use crate::perf::load::AudioStats;
use crate::project::PartId;
use crate::ui::PrimeStatus;
use crate::ui::animation::{AnimatedValue, KNOB_SPEED};
use crate::ui::block_def::{BlockDef, ChainDef2, VizType, slot_addr};
use crate::ui::cell_text::CellCx;
use crate::ui::components::{self, Head};
use crate::ui::dungeon_map;
use crate::ui::glyph::{
    BRAID_PARAMS, Braid, BraidPart, CompositeId, Cube, CubePart, FocusGlyph, Gauge, REVERB_PARAMS,
    RINGS_PARAMS, Reads, Rings, RingsPart, TAPE_GLYPH_PARAMS, Tail, VA_MIX_PARAMS, VaGlyph, VaMix,
};
use crate::ui::hint;
use crate::ui::lfo_glyph::{self, LfoGauge};
use crate::ui::mod_grid::MatrixState;
use crate::ui::nav::PageAt;
use crate::ui::orbit::door as orbit;
use crate::ui::orbit::draw::{Focus as OrbitFocus, OrbitFrame};
use crate::ui::page::PageLayout;
use crate::ui::perf::PerfStats;
use crate::ui::region::{self, Layout, RegionKind};
use crate::ui::settings::Ask;
use crate::ui::settings::prompt::{Beneath, blank_beneath, draw_prompt};
use crate::ui::settings::view::Bands;
use crate::ui::tape_glyph::{Pose, TapeGauge};
use crate::ui::theme;
use crate::ui::view::{self, SlotCtx, View};

mod cells;
mod focus;
mod viz_draw;

pub use cells::{
    CELL_VALUE_W, MATRIX_AMOUNT_SLOT, amount_of, amount_value, band_label, header_out, inert,
    led_key, look, pad_machine_cell, page_header, title_type,
};
pub(crate) use cells::{mod_info, value_text};
use focus::hint_right;

/// Every Part, as the project holds them.
pub type Parts = [crate::preset::Part; crate::hw::MAX_PARTS];

/// Everything one frame draws from, besides the renderer's own animation.
pub struct Frame<'a> {
    /// Whose page this is, for the header and its OUT warning.
    pub head: Head,
    /// The chain the map shows, and where on it; `None` in SETTINGS.
    pub map: Option<(&'static ChainDef2, PageAt)>,
    pub layout: Layout,
    /// SETTINGS' breadcrumb, list and footer.
    pub settings: Option<Bands<'a>>,
    /// A prompt over the screen.
    pub(crate) prompt: Option<&'a Ask>,
    pub def: &'static BlockDef,
    pub perf: &'a PerfStats,
    pub matrix: &'a MatrixState,
    pub sel_op: Op,
    /// What the page's slots resolve against.
    pub ctx: SlotCtx,
    /// Slot the focus band shows: the last one touched on this page.
    pub focus: usize,
    /// Live output (the oscilloscope buffer).
    pub scope: &'a [f32; crate::scope::SCOPE_LEN],
    /// The live output is above silence (header dot).
    pub sounding: bool,
    /// ORBIT's beat dot: its fill while ORBIT runs (`OrbitAnim::dot`).
    pub orbit_dot: Option<u8>,
    /// The Parts with a voice sounding (the header's Part dots).
    pub live: crate::project::PartSet,
    /// Every Part (Mixer overview) and the one being edited.
    pub parts: &'a Parts,
    pub active_part: PartId,
    /// The last MIX+PLUS outcome or MIDI learn's word, shown in the focus
    /// band in place of the value readout (private issue #21).
    pub prime_status: Option<PrimeStatus>,
    /// MIDI MAP's pointing hint (ADR 0288): over every hint the page
    /// would show, and in a BigViz status line's place.
    #[cfg(feature = "midi-map")]
    pub point: Option<hint::Hint>,
    /// The focused cell's pickup waiting: the hint that says which way the
    /// knob must go, in the focus band or on a BigViz page's status line
    /// (none with HINTS off).
    pub pickup: Option<hint::Hint>,
    /// The project's pool, for PROJECT › POOL.
    pub pool: &'a crate::project::Pool,
    /// The measured stats AUDIO LOAD and ABOUT show; `None` where not had.
    pub audio: Option<&'a AudioStats>,
    /// The card as last seen, for ABOUT.
    pub card: crate::storage::Card,
    /// Bank 2 as the boot judged it, for ABOUT.
    pub bank2: Option<crate::bank2::Bank2Status>,
    /// The master compressor's gain reduction, dB (MST's GR meter).
    pub master_gr_db: f32,
    /// The active Part's LEVEL LED fill (`ClipHold`); 0 is dark.
    pub clip: f32,
    /// MIXER › PRT's meters and key marks (ADR 0293).
    pub meters: &'a crate::ui::part_meter::PartMeters,
    /// The tempo the reverb follows and its synced time's fold.
    pub rev_clock: (
        crate::dsp::rev::sync::Tempo,
        crate::dsp::rev::sync::FoldState,
    ),
    /// Animation phase: what an animated glyph draws from.
    pub clock: crate::ui::animation::UiClock,
    /// The FX's stored params (a composite reads the chorus's).
    pub fx: &'a crate::dsp::fx_bus::FxParams,
    /// What ORBIT's pages draw: the live scene and the UI's view of it.
    pub orbit: OrbitFrame<'a>,
    /// ORBIT's reading of the focused slot, if it has its own: built once
    /// a frame, for the band's key, its gauge and its drawing.
    pub orbit_focus: Option<OrbitFocus>,
    /// THEME's HINTS: gesture hints drawn (ADR 0086).
    pub hints: bool,
    /// THEME's PAGES: how the map shows sub-pages (ADR 0145).
    pub pages: crate::ui::theme_settings::Pages,
    /// TEXT SIZE: the reading text's faces (ADR 0154).
    pub text: theme::TextSize,
    /// SYSTEM's PUSH ENCODERS: a value cell with no hint of its own hints
    /// the pushes (ADR 0140).
    pub push: bool,
    /// MIX is down: a mixer cell's band hints its PART jump in place of
    /// the fine turn (ADR 0279).
    pub mix: bool,
    /// TAPE's strip: the active Part's source, and its newest note's heads.
    pub strip: &'a crate::ui::tape_strip::Overview,
    pub heads: crate::dsp::tape_engine::Heads,
    /// The edited Part's newest voice's formant view (OP pages).
    pub formant: &'a crate::dsp::algo::engine::FormantView,
    /// The focused cell's refused choice, shown dimmed (ADR 0151).
    pub held: Option<crate::ui::held::Shown>,
    /// An LFO page's playhead: its slot's newest voice on the active Part,
    /// `None` with no voice (ADR 0177).
    pub lfo: Option<crate::ui::lfo_glyph::Head>,
    /// PIT's corner (ADR 0201).
    pub tuner: &'a crate::ui::pit_tuner::Shown,
    /// What SETTINGS › TUNING's band says of a Part's file (ADR 0259).
    pub tuned: &'a crate::ui::tuning::Tuned,
    /// The active Part's kit as KIT's band draws it.
    pub pads: crate::ui::kit_band::Pads<'a>,
}

impl<'a> Frame<'a> {
    /// What a cell's text reads from this frame.
    #[inline(always)]
    pub(crate) fn cell(&self) -> CellCx<'_> {
        CellCx {
            def: self.def,
            ctx: &self.ctx,
            held: &self.held,
            part: &self.parts[self.active_part.index()],
            focus: self.focus,
            clock: &self.clock,
            bank2: &self.bank2,
            fx: self.fx,
            rev_clock: &self.rev_clock,
        }
    }

    /// `h`, or none with HINTS off.
    /// MIDI MAP's pointing hint, if pointing (ADR 0288); none without
    /// the map.
    #[inline(always)]
    pub fn point(&self) -> Option<hint::Hint> {
        #[cfg(feature = "midi-map")]
        return self.point;
        #[cfg(not(feature = "midi-map"))]
        None
    }

    pub fn hint(&self, h: hint::Hint) -> hint::Hint {
        // Pointing's keys, whatever HINTS says: no other way out shows.
        match (self.point(), self.hints) {
            (Some(p), _) => p,
            (None, true) => h,
            (None, false) => hint::NONE,
        }
    }

    /// What the header shows beside its words: the load and the dots.
    pub fn header_status(&self) -> components::HeaderStatus {
        components::HeaderStatus {
            parts: matches!(self.head, Head::Sound(_) | Head::Mix(_)).then_some(
                components::PartDots {
                    current: self.active_part,
                    live: self.live,
                },
            ),
            sounding: self.sounding,
            load_pct: self.perf.audio_load_pct,
            orbit_dot: self.orbit_dot,
        }
    }
}

/// Full-screen renderer. Composites header, visualization, parameters, and dungeon map.
pub struct Renderer {
    /// Animated display values for the 6 encoders (normalized 0..1).
    pub anim: [AnimatedValue; 6],
    /// The same slots' set values, eased, with no modulation: what the
    /// glyphs that ignore modulation draw (CROSSFADER, and the composites
    /// through `eased_set`).
    pub set: [AnimatedValue; 6],
    /// Animated scroll offset for dungeon map sub-page branches (in pixels).
    pub branch_scroll: AnimatedValue,
    /// CUSTOM's cursor in twelfths round the circle, unwrapped, so it eases
    /// the short way across 11 and 0 (`animation::nearest`).
    pub orbit_cursor: AnimatedValue,
    /// The params a glyph reads that its page has no cell for, each
    /// eased in a lane of its own (private #284), bank 2's (`notes::Lanes`).
    pub lanes: crate::ui::notes::Lanes,
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            anim: [AnimatedValue::new(0.5).with_speed(KNOB_SPEED); 6],
            set: [AnimatedValue::new(0.5).with_speed(KNOB_SPEED); 6],
            branch_scroll: AnimatedValue::new(0.0).with_speed(0.25),
            orbit_cursor: AnimatedValue::new(0.0),
            lanes: crate::ui::notes::Lanes::new(),
        }
    }

    /// Jump the animated values (page change: nothing to lerp from).
    pub fn snap_to_current(&mut self, values: [f32; 6]) {
        for (a, &v) in self.anim.iter_mut().zip(values.iter()) {
            a.snap(v);
        }
        for (a, &v) in self.set.iter_mut().zip(values.iter()) {
            a.snap(v);
        }
    }

    /// Render the full screen: every region of the page's layout.
    pub fn draw_with_def<D>(&self, display: &mut D, f: &Frame)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let _ = Rectangle::new(
            Point::zero(),
            Size::new(theme::SCREEN_W as u32, theme::SCREEN_H as u32),
        )
        .draw_styled(&PrimitiveStyle::with_fill(theme::BG), display);
        for &(kind, _, _) in f.layout.regions() {
            self.draw_region_with_def(display, kind, f);
        }
        Self::blank_beneath_prompt(display, f);
        self.draw_region_with_def(display, RegionKind::Prompt, f);
    }

    /// Under an opening prompt: the panel's band over a SETTINGS list,
    /// all but the header and map over a page.
    pub fn blank_beneath_prompt<D>(display: &mut D, f: &Frame)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        if f.prompt.is_some() {
            let on = match f.settings {
                Some(_) => Beneath::List,
                None => Beneath::Page,
            };
            blank_beneath(display, on);
        }
    }

    /// Draw a single region. The caller has already cleared it.
    pub fn draw_region_with_def<D>(&self, display: &mut D, kind: RegionKind, f: &Frame)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let (def, matrix_state) = (f.def, f.matrix);
        match kind {
            RegionKind::Header => self.draw_header(display, f),
            RegionKind::Focus => self.draw_focus(display, f),
            RegionKind::Viz => match def.layout {
                PageLayout::CellGrid => self.draw_band_viz(display, f),
                PageLayout::BigViz => self.draw_big_viz(display, f),
                PageLayout::Matrix => {}
            },
            RegionKind::Cells => self.draw_cells(display, f, theme::CELL_LABEL_Y),
            RegionKind::Grid => crate::ui::mod_grid::draw_grid(
                display,
                matrix_state,
                amount_of(self.anim[MATRIX_AMOUNT_SLOT].target()),
                inert(f),
            ),
            RegionKind::Nav => {
                if let Some((chain, at)) = f.map {
                    dungeon_map::draw(
                        display,
                        chain,
                        at,
                        f.ctx.models(),
                        f.pages,
                        (self.branch_scroll.current() * theme::BRANCH_LINE_HEIGHT as f32) as i32,
                    );
                }
            }
            RegionKind::Crumbs => {
                if let Some(b) = &f.settings {
                    b.draw_crumbs(display, f.header_status())
                }
            }
            RegionKind::List => {
                if let Some(b) = &f.settings {
                    b.draw_list(display)
                }
            }
            RegionKind::Footer => {
                if let Some(b) = &f.settings {
                    b.draw_footer(display)
                }
            }
            RegionKind::Prompt => {
                if let Some(a) = f.prompt {
                    a.with_view(|v| draw_prompt(display, v))
                }
            }
        }
    }

    /// What an ORBIT viz draws, for its region's key; 0 on any other.
    pub fn orbit_viz_key(&self, f: &Frame) -> u32 {
        orbit::viz_key(f.def, &f.orbit, f.ctx.ring, self.orbit_cursor.current())
    }

    /// A hash of slot `i`'s printed text at its target, and of the focused
    /// cell's pickup hint: a move below the display resolution leaves it, a
    /// change in the number changes it.
    pub fn text_key(&self, f: &Frame, i: usize) -> u32 {
        if view::view(f.def, i, &f.ctx) == View::Empty {
            return 0;
        }
        let text = value_text(f, i, self.set[i].target());
        let label = band_label(f, &view::view(f.def, i, &f.ctx));
        // The focused cell's pickup hint rides with its text (§ 8.3).
        let pickup = f.pickup.map_or(0, |h| h.as_ptr() as usize as u32);
        // LEVEL's cell and band follow the Part's expression (private #945).
        let by = f.meters.lowered().key();
        region::settings_key(&[text.as_str().as_bytes(), label.as_str().as_bytes()]) ^ pickup ^ by
    }

    /// The matrix amount as printed (the target's `amount_of`).
    pub fn amount_key(&self) -> u32 {
        amount_of(self.anim[MATRIX_AMOUNT_SLOT].target()) as u8 as u32
    }

    /// The focused slot's gauge, by its glyph; ORBIT's own where it reads
    /// the slot itself.
    pub fn gauge(&self, f: &Frame) -> Gauge {
        if let Some(o) = &f.orbit_focus {
            return components::fit_gauge(o.text.as_str(), o.gauge);
        }
        let view = view::view(f.def, f.focus, &f.ctx);
        let (fmt, glyph, focused) = (view.fmt(), view.glyph(), view.addr());
        let value = match glyph {
            FocusGlyph::Crossfader
            | FocusGlyph::Staff
            | FocusGlyph::Wave
            | FocusGlyph::Stability
            | FocusGlyph::Feedback => self.set[f.focus].current(),
            _ => self.anim[f.focus].current(),
        };
        let frame = f.clock.frame();
        let text = value_text(f, f.focus, self.set[f.focus].target());
        let g = super::glyph::gauge(glyph, value, fmt, |reads| match reads {
            Reads::Composite(id) => {
                // Which of the composite's params has focus.
                let focus = id.params().iter().position(|&a| Some(a) == focused);
                match id {
                    // MODE is a choice: read as stored, never through the
                    // modes between on its way (ADR 0324).
                    CompositeId::ChorusBraid => Gauge::Braid(Braid {
                        mode: ChorusMode::from_u8(f.fx.chorus.mode),
                        ..Braid::from_set(
                            self.eased_set(f, BRAID_PARAMS),
                            focus.map(|i| BraidPart::ALL[i]),
                            frame,
                        )
                    }),
                    CompositeId::DelayRings => Gauge::Rings(Rings::from_set(
                        self.eased_set(f, RINGS_PARAMS),
                        focus.map(|i| RingsPart::ALL[i]),
                        frame,
                    )),
                    // The cube is QUAD's picture; the others draw their TAIL.
                    // The cube's params lead `REVERB_PARAMS`.
                    CompositeId::Reverb => {
                        let set = self.eased_set(f, REVERB_PARAMS);
                        if f.ctx.rev == ReverbType::Quad {
                            Gauge::Cube(Cube::from_set(
                                core::array::from_fn(|i| set[i]),
                                focus.and_then(|i| CubePart::ALL.get(i).copied()),
                                frame,
                            ))
                        } else {
                            Gauge::Tail(Tail::from_set(
                                f.ctx.rev,
                                set,
                                (f.fx.reverb.sync, f.rev_clock),
                                focus,
                                frame,
                            ))
                        }
                    }
                }
            }
            // LOOPFM: WAVE is the oscillator's loop depth (private #667).
            Reads::Va(VaGlyph::Wave(osc)) => {
                let [wave, shape] = self.eased_set(f, osc.params());
                let [blend] = self.eased_set(f, [VA_MIX_PARAMS[1]]);
                // MODE is a choice: read as stored, never through the
                // modes between on its way.
                let mode = f.parts[f.active_part.index()].sound.params.va.mode;
                if mode == crate::dsp::va::VaMode::LoopFm {
                    Gauge::VaLoop(super::glyph::LoopB0::new(crate::dsp::va::lbfm::target_b0(
                        blend, wave,
                    )))
                } else {
                    Gauge::VaWave(Morph {
                        wave: Unit::new(wave),
                        shape: Unit::new(shape),
                    })
                }
            }
            Reads::Va(VaGlyph::Mode) => {
                Gauge::VaMix(VaMix::from_set(self.eased_set(f, VA_MIX_PARAMS)))
            }
            // Without TAPE's DSP (the bench) there is no glyph to draw.
            Reads::Tape if !cfg!(feature = "tape") => Gauge::None,
            Reads::Tape => {
                use crate::dsp::tape_engine::TapeEngineParams as T;
                // MODEL names the machine: its still identity.
                let pose = if focused.is_some_and(|a| a.param == T::MODEL) {
                    Pose::Still
                } else {
                    Pose::Live
                };
                let set = self.eased_set(f, TAPE_GLYPH_PARAMS);
                Gauge::Tape(TapeGauge::of_set(set, pose))
            }
            Reads::Lfo => match focused.map(|a| a.block) {
                Some(BlockRef::Lfo(s)) => {
                    let kind = f.ctx.lfos[s.index()];
                    let p = focused.map_or(crate::block::ParamId(0), |a| a.param);
                    lfo_glyph::glyph_for(kind, p).map_or(Gauge::None, |glyph| {
                        Gauge::Lfo(LfoGauge {
                            glyph,
                            wave: self.lfo_wave(f, s),
                        })
                    })
                }
                _ => Gauge::None,
            },
            Reads::Drum => f.ctx.pad.map_or(Gauge::None, Gauge::Drum),
            Reads::Va(VaGlyph::Blend) => {
                // MODE as stored, as WAVE's reads it: a choice never rolls
                // through the modes between.
                let [amount] = self.eased_set(f, [VA_MIX_PARAMS[1]]);
                Gauge::Blend {
                    value: amount,
                    mode: f.parts[f.active_part.index()].sound.params.va.mode,
                }
            }
        });
        components::fit_gauge(text.as_str(), g)
    }

    /// LFO slot `s`'s wave on its page, from its set values eased.
    fn lfo_wave(&self, f: &Frame, s: LfoSlot) -> lfo_glyph::Wave {
        lfo_glyph::wave(
            f.ctx.lfos[s.index()],
            self.eased_set(f, lfo_glyph::params(s)),
        )
    }

    /// The LFO scope's playhead on its page, if this is one.
    pub fn lfo_dot(&self, f: &Frame) -> Option<lfo_glyph::Dot> {
        match f.def.viz {
            VizType::Lfo(s) => Some(lfo_glyph::Dot::of(&self.lfo_wave(f, s), f.lfo)),
            _ => None,
        }
    }

    /// Redraw only the LFO scope's playhead, moved from `was` (its old and
    /// new boxes, each cleared and drawn whole within it); the rows to
    /// flush.
    pub fn redraw_lfo_dot<D>(
        &self,
        display: &mut D,
        fb: impl Fn(&mut D) -> &mut [u16],
        f: &Frame,
        was: lfo_glyph::Dot,
    ) -> [(u16, u16); 2]
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let VizType::Lfo(s) = f.def.viz else {
            return [(0, 0); 2];
        };
        let w = self.lfo_wave(f, s);
        let now = lfo_glyph::Dot::of(&w, f.lfo);
        let (ys, _) = lfo_glyph::columns(&w);
        let boxes = [was, now].map(|dot| dot.rect(&ys));
        for (x, y, bw, bh) in boxes {
            Self::clear_rect_fb(fb(display), x, y, bw, bh);
        }
        // The curve under each box's columns, then the dot on top.
        for (x, _, bw, _) in boxes {
            let c0 = (x - theme::VIZ_LEFT).max(0) as usize;
            let c1 = (x + bw - theme::VIZ_LEFT).max(0) as usize;
            lfo_glyph::draw_scope_cols(display, &w, now, c0..c1);
        }
        boxes.map(|(_, y, _, bh)| (y.max(0) as u16, (y + bh) as u16))
    }

    /// A composite's inputs, `addrs`' set values normalized: eased (`set`)
    /// where the page has a slot for one, else in its lane off the page
    /// (`off_page`); never `anim` or anything modulated, so the glyph only
    /// ever moves by its own animation.
    fn eased_set<const N: usize>(&self, f: &Frame, addrs: [ParamAddr; N]) -> [f32; N] {
        let mut out = [0.0; N];
        self.eased_into(f, &addrs, &mut out);
        out
    }

    /// `eased_set` once for every size, out of line.
    #[inline(never)]
    fn eased_into(&self, f: &Frame, addrs: &[ParamAddr], out: &mut [f32]) {
        for (o, &a) in out.iter_mut().zip(addrs) {
            let stored = Stored(f)
                .block(a.block)
                .map_or(0.0, |b| b.normalized(a.param));
            *o = match (0..f.def.params.len()).find(|&s| slot_addr(f.def, s, &f.ctx) == Some(a)) {
                Some(s) => self.set[s].current(),
                None => self.off_page(a, stored),
            };
        }
    }

    /// `at`'s value in its lane off the page, `stored` until it has one
    /// or with bank 2 closed (private #284).
    #[inline(never)]
    fn off_page(&self, at: ParamAddr, stored: f32) -> f32 {
        let mut out = stored;
        crate::bank2::ui_door(|u| {
            u.notes(crate::ui::notes::Ask::Lane {
                lanes: &self.lanes,
                at,
                out: &mut out,
            })
        });
        out
    }

    /// The gauge the focus band shows now: none while a prime status holds
    /// the band, or for an absent or empty slot, or a dimmed one but for
    /// TAPE's machine glyph, which a cell its machine ignores leaves as it
    /// was (ADR 0173).
    pub fn shown_gauge(&self, f: &Frame) -> Option<Gauge> {
        let plain = f.def.layout != PageLayout::Matrix
            && !matches!(f.def.viz, VizType::AudioStats | VizType::Pool);
        if !plain || f.prime_status.is_some() || view::view(f.def, f.focus, &f.ctx) == View::Empty {
            return None;
        }
        match look(f, f.focus) {
            components::Look::Live => Some(self.gauge(f)),
            // A TAPE cell its machine ignores, an LFO cell its mode
            // ignores, keep their glyph (ADR 0173, 0177).
            components::Look::Dimmed => {
                Some(self.gauge(f)).filter(|g| matches!(g, Gauge::Tape(_) | Gauge::Lfo(_)))
            }
            _ => None,
        }
    }

    /// Redraw only `gauge` (the shown one) in its box, if it has one; the
    /// rows to flush.
    pub fn redraw_gauge<D>(
        display: &mut D,
        fb: impl FnOnce(&mut D) -> &mut [u16],
        gauge: Gauge,
        hint: hint::Hint,
        text: theme::TextSize,
    ) -> Option<(u16, u16)>
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let (x, y, w, h) = components::gauge_rect(&gauge)?;
        Self::clear_rect_fb(fb(display), x, y, w, h);
        components::draw_gauge(display, gauge);
        // The box clears the hint's top row where the two meet.
        hint::focus(display, hint, text, hint_right(&gauge));
        Some((y as u16, (y + h) as u16))
    }
}

/// The edited Part's stored blocks and the FX's, read-only.
struct Stored<'f, 'a>(&'f Frame<'a>);

impl BlockRead for Stored<'_, '_> {
    fn block(&self, b: crate::addr::BlockRef) -> Option<crate::addr::BlockView<'_>> {
        let p = &self.0.parts[self.0.active_part.index()];
        crate::project::part_block(&p.sound, &p.mix, self.0.fx, b)
    }
}
