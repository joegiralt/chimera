// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::drum::types::PadMachine;
use crate::perf::load::AudioStats;
use crate::project::PartId;
use crate::scope::SCOPE_LEN;

use super::UiState;
use super::block_def::VizType;
use super::components::Head;
use super::fmt::FmtBuf;
use super::library::BrowserTab as Tab;
use super::nav::{Browse, Rung};
use super::page::PageLayout;
use super::perf::PerfStats;
use super::renderer::Renderer;
use super::settings::Ask;
use super::settings::prompt;
use super::theme_settings::Pages;
use super::view::View;
use super::{
    about_page, audio_page, browser, cc, components, glyph, lfo_glyph, orbit, pool_page, region,
    renderer, saver, theme, view, viz,
};

impl UiState {
    /// Render full screen with `scope` as the live output (tests pass a
    /// fixed buffer so screen goldens are deterministic).
    pub fn render_with_scope<D>(&self, display: &mut D, perf: &PerfStats, scope: &[f32; SCOPE_LEN])
    where
        D: embedded_graphics::draw_target::DrawTarget<
                Color = embedded_graphics::pixelcolor::Rgb565,
            >,
    {
        self.render_with_audio(display, perf, None, scope);
    }

    /// The focused cell's gauge as the next render's focus band draws it,
    /// before the band fits it to the value (chimera-screen's glyph).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn focus_gauge_for_test(&self, scope: &[f32; SCOPE_LEN]) -> glyph::Gauge {
        let perf = PerfStats::zero();
        let frame = self.frame(&perf, None, scope);
        if view::view(frame.def, frame.focus, &frame.ctx) == View::Empty {
            return glyph::Gauge::None;
        }
        self.renderer.gauge(&frame)
    }

    /// The screensaver, if the screen is asleep: drawn and `true`.
    fn draw_saver<D>(&self, display: &mut D, scope: &[f32; SCOPE_LEN]) -> bool
    where
        D: embedded_graphics::draw_target::DrawTarget<
                Color = embedded_graphics::pixelcolor::Rgb565,
            >,
    {
        let asleep = self.idle.asleep();
        if asleep {
            saver::draw(display, scope, &saver::Readout::capture(scope));
        }
        asleep
    }

    /// Render full screen with `scope` as the live output and `audio` behind
    /// SYSTEM › ABOUT and DIAGNOSTICS › AUDIO LOAD.
    pub fn render_with_audio<D>(
        &self,
        display: &mut D,
        perf: &PerfStats,
        audio: Option<&AudioStats>,
        scope: &[f32; SCOPE_LEN],
    ) where
        D: embedded_graphics::draw_target::DrawTarget<
                Color = embedded_graphics::pixelcolor::Rgb565,
            >,
    {
        if self.draw_saver(display, scope) {
            return;
        }
        if let Some((part, b)) = self.loc.browse() {
            let _ = display.clear(theme::BG);
            self.draw_browser(display, part, b);
            self.draw_prompt(display);
            return;
        }
        self.renderer
            .draw_with_def(display, &self.frame(perf, audio, scope));
    }

    /// The Sound rung's browser, on the tab B picked.
    fn draw_browser<D>(&self, d: &mut D, part: PartId, b: Browse)
    where
        D: embedded_graphics::draw_target::DrawTarget<
                Color = embedded_graphics::pixelcolor::Rgb565,
            >,
    {
        let (view, cursor, scroll) = match self.lib.tab {
            Tab::Project => (browser::BrowserView::Project, b.cursor(), b.scroll()),
            Tab::Library | Tab::Factory => (
                browser::BrowserView::Library(&self.lib, &self.lib.this),
                b.lib_cursor(),
                b.lib_scroll(),
            ),
        };
        let (hints, refusal, text) = (self.theme.hints, self.refusal(), self.theme.text);
        browser::draw(
            d,
            &self.project,
            view,
            part,
            cursor,
            scroll,
            hints,
            refusal,
            text,
        );
    }

    /// The open prompt's panel, if any, over the Sound rung.
    fn draw_prompt<D>(&self, d: &mut D)
    where
        D: embedded_graphics::draw_target::DrawTarget<
                Color = embedded_graphics::pixelcolor::Rgb565,
            >,
    {
        if let Some(a) = self.prompt() {
            prompt::blank_beneath(d, prompt::Beneath::Page);
            a.with_view(|v| prompt::draw_prompt(d, v));
        }
    }

    /// Whose page the header names.
    fn head(&self) -> Head {
        match self.loc.rung() {
            Rung::Pages(p, _) | Rung::Sound(p) => Head::Sound(p),
            Rung::Mixer(p, _) | Rung::Fx(p, _) => Head::Mix(p),
            Rung::Settings(_) => Head::Settings,
            Rung::Orbit(o) if o.page().node() as usize == orbit::RING_NODE => Head::Ring(o.ring()),
            Rung::Orbit(_) => Head::Orbit(self.project.orbit().current()),
        }
    }

    /// The page name the header draws (`FILTER`, `SENDS`, the exciter's
    /// name, ` / A` or ` / B` on an ENV page), short when the line is full;
    /// `None` where no header is drawn: SETTINGS and the Sound rung.
    pub fn page_name(&self) -> Option<FmtBuf> {
        matches!(
            self.loc.rung(),
            Rung::Pages(..) | Rung::Mixer(..) | Rung::Fx(..) | Rung::Orbit(..)
        )
        .then(|| self.page_title())
    }

    /// `page_name` where a header is drawn: Pages, Mixer, FX and ORBIT.
    pub fn page_title(&self) -> FmtBuf {
        self.page_header().name
    }

    /// The header the page draws: context, name and warning.
    pub fn page_header(&self) -> components::HeaderText {
        renderer::page_header(
            self.head(),
            self.page_def(),
            self.focused_slot(),
            &self.ctx(),
            self.project.perf().parts(),
            self.bank2,
        )
    }

    /// The focus band's gauge as the next frame draws it, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn shown_gauge(&self) -> Option<glyph::Gauge> {
        let perf = PerfStats::zero();
        let scope = [0.0; SCOPE_LEN];
        self.renderer.shown_gauge(&self.frame(&perf, None, &scope))
    }

    /// What one frame draws from.
    pub(super) fn frame<'a>(
        &'a self,
        perf: &'a PerfStats,
        audio: Option<&'a AudioStats>,
        scope: &'a [f32; SCOPE_LEN],
    ) -> renderer::Frame<'a> {
        let cx = self.cx();
        let def = self.page_def();
        let settings = self.loc.settings();
        let (ctx, focus, orbit) = (self.ctx(), self.focused_slot(), self.orbit_frame());
        let status = self.band_status();
        let anim = &self.renderer.anim;
        renderer::Frame {
            head: self.head(),
            map: self.loc.page(&cx).filter(|_| settings.is_none()),
            layout: self.layout(),
            settings: self.bands(),
            prompt: self.prompt(),
            def,
            perf,
            matrix: &self.matrix_state,
            sel_op: self.sel_op,
            orbit_focus: orbit::door::focus(def, focus, &ctx, &orbit, self.theme.hints, |i| {
                anim[i].current()
            }),
            hints: self.theme.hints,
            pages: self.theme.pages,
            text: self.theme.text,
            push: self.push_on(),
            mix: self.mix_held,
            ctx,
            focus,
            scope,
            sounding: crate::scope::peak(scope) > crate::scope::SOUNDING_PEAK,
            orbit_dot: self.orbit.anim.dot(),
            live: self.live,
            parts: self.project.perf().parts(),
            active_part: self.active_part,
            prime_status: status,
            #[cfg(feature = "midi-map")]
            point: Self::point_band(status),
            pickup: self
                .pickup()
                .filter(|_| self.theme.hints)
                .map(cc::pickup_hint),
            pool: self.project.pool(),
            audio,
            card: self.card,
            bank2: self.bank2,
            master_gr_db: crate::meter::MASTER_GR.read(),
            clip: self.clip[self.active_part.index()].fill(),
            meters: &self.meters,
            rev_clock: crate::meter::rev_clock(),
            clock: self.clock,
            fx: &self.project.perf().fx,
            orbit,
            strip: &self.overview,
            heads: self.heads,
            lfo: self.lfo_head,
            tuner: &self.tuner.shown,
            tuned: &self.tuned,
            formant: &self.formant,
            held: self.held_choice(),
            pads: crate::ui::kit_band::Pads {
                kit: self.project.kit(self.active_part),
                selected: self.project.selected_pad(self.active_part),
                lit: self.project.pad_lights(self.active_part).lit(),
            },
        }
    }

    /// What ORBIT's pages draw from.
    fn orbit_frame(&self) -> orbit::draw::OrbitFrame<'_> {
        orbit::draw::OrbitFrame::new(self.project.orbit(), &self.orbit)
    }

    /// The bands on screen: a page's, or SETTINGS' list or leaf.
    fn layout(&self) -> region::Layout {
        let def = self.page_def();
        match self.loc.settings() {
            Some(s) => region::Layout::Settings(s.at_leaf().map(|_| def.layout)),
            None => region::Layout::Page(def.layout),
        }
    }

    /// Where the UI is as (place, node, sub) for the header and map keys:
    /// Part n's pages 64 + 8 × its chain + n (a program change swaps the
    /// chain under a page that stays put, private #1068), its mixer 10 + n, its
    /// Sound rung 30 + n, SETTINGS 20, ORBIT on ring r 40 + r.
    fn loc_tag(&self) -> (u8, u8, u8) {
        let place = match (self.loc.settings(), self.loc.part(), self.loc.orbit()) {
            (_, _, Some(o)) => 40 + o.ring().get(),
            (Some(_), _, _) | (_, None, _) => 20,
            (_, Some(p), _) if self.loc.on_mixer() => 10 + p.index() as u8,
            (_, Some(p), _) if self.loc.browse().is_some() => 30 + p.index() as u8,
            (_, Some(p), _) => 64 + 8 * self.chain_of(p) as u8 + p.index() as u8,
        };
        let at = self
            .loc
            .page(&self.cx())
            .map_or((0, 0), |(_, at)| (at.node(), at.sub()));
        (place, at.0, at.1)
    }

    /// Snapshot of what region `kind` shows; a region redraws when it changes.
    /// `shown` is the focus band's gauge this frame (`Renderer::shown_gauge`).
    fn region_data(
        &self,
        kind: region::RegionKind,
        f: &renderer::Frame,
        shown: Option<glyph::Gauge>,
    ) -> region::RegionData {
        use region::{RegionData, RegionKind};
        let mut qvalues = region::quantize_values(&self.renderer.set);
        // SOURCE's text isn't an animated value: its cell and band key on it.
        for (i, q) in qvalues.iter_mut().enumerate() {
            if let View::Source(s) = view::view(f.def, i, &f.ctx) {
                *q = s.key() as u16;
            }
        }
        let audio_page = f.def.viz == VizType::AudioStats;
        let (chain, node, sub) = self.loc_tag();
        match kind {
            RegionKind::Header => RegionData::header(
                chain,
                node,
                sub,
                renderer::title_type(f.def, &f.ctx.envs),
                renderer::header_out(f) as u8,
                f.header_status(),
            )
            .with_names(match (f.head, f.ctx.pad) {
                (Head::Orbit(n), _) => u16::from(n.get()) + 1,
                (Head::Sound(_), Some(m)) if view::edits_pad(f.def, f.focus, &f.ctx) => {
                    1 + (f.ctx.sel_pad.index() * PadMachine::ALL.len() + m.index()) as u16
                }
                _ => 0,
            }),
            RegionKind::Focus if f.def.layout == PageLayout::Matrix => RegionData::route(
                self.matrix_state.sel_row as u8,
                self.matrix_state.sel_col as u8,
                self.matrix_state.num_cols() as u8,
                qvalues[renderer::MATRIX_AMOUNT_SLOT],
            )
            .keyed(self.matrix_state.rev, matrix_inert(f, &self.renderer)),
            RegionKind::Focus => RegionData::focus(
                self.page,
                f.focus as u8,
                if audio_page {
                    audio_page::focus_key(f.audio)
                } else if f.def.viz == VizType::Pool {
                    pool_page::focus_key(f.pool)
                } else {
                    qvalues[f.focus]
                },
                renderer::look(f, f.focus),
                f.prime_status,
            )
            .with_gauge(shown.map_or(0, |g| g.outside_key()))
            .with_text(
                region::fold_keys(
                    f.orbit_focus
                        .as_ref()
                        .map_or_else(|| rev_clock_key(f), |o| o.key())
                        .into(),
                    &[
                        self.renderer.text_key(f, f.focus),
                        // VOICES' N OF M TONES: M's Sound, the tones
                        // sounding and what admission holds back; a
                        // carry's hint: its source and target.
                        u32::from(f.mix)
                            ^ f.parts
                                .get(f.active_part.index())
                                .map_or(0, |part| part.sound.stamp().key()),
                        u32::from(f.audio.map_or(0, |stats| stats.reserve)) << 16
                            | u32::from(f.formant.tones) << 8
                            | f.ctx.prism.carrying.map_or(0, |from| {
                                u32::try_from(1 + 8 * from.index() + f.ctx.prism.sel.index())
                                    .unwrap_or(0)
                            }),
                    ],
                ),
                f.hints,
                matches!(f.head, Head::Mix(_)),
            )
            .animated(glyph::anim_key(
                shown.is_some_and(|g| g.animates()),
                f.clock.frame(),
            )),
            RegionKind::Viz => {
                let (values, live) = self.renderer.viz_inputs(f);
                let dot = self.renderer.lfo_dot(f).map_or(0, lfo_glyph::Dot::key);
                // BigViz pages have no focus band: their viz carries the
                // prime status instead.
                let status = f
                    .prime_status
                    .filter(|_| f.def.layout == PageLayout::BigViz);
                RegionData::viz_with_status(self.page, values, live, status)
                    .with_orbit(self.renderer.orbit_viz_key(f))
                    .with_mark(self.renderer.mark_key(f))
                    .with_dot(dot)
            }
            RegionKind::Cells => {
                let looks = (0..6).fold(0u32, |k, i| k | (renderer::look(f, i) as u32) << (2 * i));
                RegionData::cells(
                    self.page,
                    match f.def.viz {
                        VizType::AudioStats => audio_page::cells_key(f.audio),
                        VizType::Pool => pool_page::cells_key(f.pool),
                        VizType::About => about_page::cells_key(f.audio, f.card),
                        _ => qvalues,
                    },
                    f.focus as u8,
                    self.matrix_state.num_cols() as u16,
                    core::array::from_fn(|i| renderer::mod_info(f, i).map(f32::to_bits)),
                )
                .keyed(self.matrix_state.rev, looks | renderer::led_key(f) << 12)
                // A bar's end pixel moves by less than a quantum as its value
                // eases home: key the exact values the bars draw.
                .with_text_key(
                    region::fold_keys(
                        rev_text_key(f),
                        &core::array::from_fn::<_, 12, _>(|i| match i {
                            0..6 => self.renderer.text_key(f, i),
                            _ => self.renderer.set[i - 6].current().to_bits(),
                        }),
                    )
                    .into(),
                )
            }
            // ROW draws no scroll: the list's easing redraws nothing.
            RegionKind::Nav => RegionData::nav(
                chain,
                node,
                sub,
                match f.pages {
                    Pages::Row => 0,
                    Pages::Stack => region::quantize(self.renderer.branch_scroll.current()),
                },
                f.ctx.model as u8 | f.ctx.tape.index() << 4,
                f.pages as u8,
            ),
            RegionKind::Grid => RegionData::grid_with_value(
                self.matrix_state.sel_row as u8,
                self.matrix_state.sel_col as u8,
                self.matrix_state.scroll_x as u8,
                qvalues[renderer::MATRIX_AMOUNT_SLOT],
            )
            .keyed(self.matrix_state.rev, matrix_inert(f, &self.renderer)),
            RegionKind::Crumbs | RegionKind::List | RegionKind::Footer => {
                let key = f.settings.map_or(0, |b| match kind {
                    RegionKind::Crumbs => b.crumbs_key(f.header_status()),
                    RegionKind::List => b.list_key(),
                    _ => b.footer_key(),
                });
                RegionData::Settings { key }
            }
            RegionKind::Prompt => {
                let key = f.prompt.map_or(0, Ask::key);
                RegionData::Overlay { key }
            }
        }
    }

    /// Prime the region set after an initial full render, so render_dirty
    /// won't redundantly redraw everything on the first call.
    pub fn prime_regions(
        &mut self,
        perf: &PerfStats,
        audio: Option<&AudioStats>,
        scope: &[f32; SCOPE_LEN],
    ) {
        self.region_set
            .set_screen(self.layout(), self.prompt_open());
        self.region_set.drawn_hints = Some((self.theme.hints, self.push_on(), self.theme.text));
        let mut data = [region::RegionData::sentinel_header(); region::MAX_REGIONS];
        {
            let f = self.frame(perf, audio, scope);
            let shown = self.renderer.shown_gauge(&f);
            for (d, r) in data.iter_mut().zip(self.region_set.active_regions()) {
                *d = self.region_data(r.kind, &f, shown);
            }
        }
        for (r, d) in self.region_set.active_regions_mut().iter_mut().zip(data) {
            r.prev_data = d;
        }
    }

    /// THEME's HINTS, SYSTEM's PUSH ENCODERS (the push hint) or TEXT SIZE
    /// moved since the bands were drawn, noted as drawn now: every band and
    /// the browser redraw, so no page keys its band on them.
    fn hints_moved(&mut self) -> bool {
        let now = Some((self.theme.hints, self.push_on(), self.theme.text));
        core::mem::replace(&mut self.region_set.drawn_hints, now) != now
    }

    /// The key region `kind` was last drawn with, if the page has it.
    pub fn drawn_key(&self, kind: region::RegionKind) -> Option<region::RegionData> {
        self.region_set
            .active_regions()
            .iter()
            .find(|r| r.kind == kind)
            .map(|r| r.prev_data)
    }

    /// Render only dirty regions, with `scope` as the live output and
    /// `audio` behind ABOUT and AUDIO LOAD. Returns list of (y_start, y_end)
    /// pairs to flush. Slots with (0, 0) are unused.
    pub fn render_dirty_with_audio<D>(
        &mut self,
        display: &mut D,
        perf: &PerfStats,
        audio: Option<&AudioStats>,
        scope: &[f32; SCOPE_LEN],
    ) -> [(u16, u16); region::MAX_REGIONS]
    where
        D: embedded_graphics::draw_target::DrawTarget<
                Color = embedded_graphics::pixelcolor::Rgb565,
            > + chimera_hal::ChimeraDisplay,
    {
        // Asleep: the screensaver alone, ~7 Hz, the whole screen.
        if self.idle.asleep() {
            let mut flush_list = [(0u16, 0u16); region::MAX_REGIONS];
            if self.saver_frames >= saver::REDRAW_FRAMES {
                self.saver_frames = 0;
                self.saver_drawn = true;
                self.draw_saver(display, scope);
                flush_list[0] = (0, chimera_hal::SCREEN_HEIGHT);
            }
            return flush_list;
        }
        // Awake again: every region and the browser redraw over it.
        if core::mem::take(&mut self.saver_drawn) {
            self.saver_frames = saver::REDRAW_FRAMES;
            self.region_set.prev_screen = None;
            self.browser_dirty = true;
        }
        let hints_moved = self.hints_moved();
        // The Sound rung's browser: one flush region, redrawn only while
        // dirty (opened, cursor/scroll moved; #7).
        if let Some((part, b)) = self.loc.browse() {
            let mut flush_list = [(0u16, 0u16); region::MAX_REGIONS];
            if self.browser_dirty || hints_moved {
                let fb = display.pixel_buffer();
                Renderer::clear_region_fb(fb, 0, chimera_hal::SCREEN_HEIGHT);
                self.draw_browser(display, part, b);
                self.draw_prompt(display);
                // Invalidate region set so normal layout forces full rebuild on exit
                self.region_set.prev_screen = None;
                flush_list[0] = (0, chimera_hal::SCREEN_HEIGHT);
                self.browser_dirty = false;
            }
            return flush_list;
        }

        let layout = self.layout();
        let mut flush_list = [(0u16, 0u16); region::MAX_REGIONS];
        let mut flush_count = 0;

        // Rebuild regions if layout changed
        let screen = (layout, self.prompt_open());
        let fresh = self.region_set.prev_screen != Some(screen) || hints_moved;
        if fresh {
            self.region_set.set_screen(layout, screen.1);
        }
        // Beneath a prompt the screen is frozen: drawn once, then only the
        // panel redraws, when its key moves.
        let frozen = screen.1 && !fresh;

        let count = self.region_set.count as usize;
        let mut data = [region::RegionData::sentinel_header(); region::MAX_REGIONS];
        {
            let f = self.frame(perf, audio, scope);
            // The focus band's gauge, resolved once for the frame.
            let shown = self.renderer.shown_gauge(&f);
            for i in 0..count {
                let r = self.region_set.regions[i];
                let prompt = r.kind == region::RegionKind::Prompt;
                if frozen && !prompt {
                    data[i] = r.prev_data;
                    continue;
                }
                data[i] = self.region_data(r.kind, &f, shown);
                // Only an animated glyph moved: redraw its box alone.
                if r.kind == region::RegionKind::Focus
                    && data[i] != r.prev_data
                    && data[i].without_anim() == r.prev_data.without_anim()
                    && let Some(gauge) = shown
                    && let Some(rows) = renderer::Renderer::redraw_gauge(
                        display,
                        |d| d.pixel_buffer(),
                        gauge,
                        renderer::Renderer::focus_hint(&f),
                        f.text,
                    )
                {
                    flush_list[flush_count] = rows;
                    flush_count += 1;
                } else if r.kind == region::RegionKind::Viz
                    && data[i] != r.prev_data
                    && data[i].without_dot() == r.prev_data.without_dot()
                    && flush_count + 2 <= region::MAX_REGIONS
                {
                    // Only the LFO scope's playhead moved: its two boxes.
                    let was = lfo_glyph::Dot::from_key(r.prev_data.dot());
                    for rows in self
                        .renderer
                        .redraw_lfo_dot(display, |d| d.pixel_buffer(), &f, was)
                    {
                        flush_list[flush_count] = rows;
                        flush_count += 1;
                    }
                } else if r.kind == region::RegionKind::Viz
                    && data[i] != r.prev_data
                    && data[i].without_mark() == r.prev_data.without_mark()
                    && flush_count + viz::ModMark::BOXES.len() <= region::MAX_REGIONS
                {
                    // Only the modulation mark moved: its boxes alone.
                    for (x, y, w, h) in viz::ModMark::BOXES {
                        renderer::Renderer::clear_rect_fb(display.pixel_buffer(), x, y, w, h);
                        flush_list[flush_count] = (y as u16, (y + h) as u16);
                        flush_count += 1;
                    }
                    self.renderer.filter_mark(&f).draw(display);
                } else if data[i] != r.prev_data {
                    // The panel is opaque over its own last frame; what it
                    // lands on blanks once, as it opens.
                    if !prompt {
                        renderer::Renderer::clear_region_fb(
                            display.pixel_buffer(),
                            r.y_start,
                            r.y_end,
                        );
                    } else if fresh {
                        renderer::Renderer::blank_beneath_prompt(display, &f);
                    }
                    self.renderer.draw_region_with_def(display, r.kind, &f);
                    flush_list[flush_count] = (r.y_start, r.y_end);
                    flush_count += 1;
                }
            }
        }
        for (r, d) in self.region_set.regions[..count].iter_mut().zip(data) {
            r.prev_data = d;
        }

        flush_list
    }

    /// Render only dirty regions, with `scope` as the live output. Returns
    /// list of (y_start, y_end) pairs to flush. Slots with (0, 0) are unused.
    pub fn render_dirty_with_scope<D>(
        &mut self,
        display: &mut D,
        perf: &PerfStats,
        scope: &[f32; SCOPE_LEN],
    ) -> [(u16, u16); region::MAX_REGIONS]
    where
        D: embedded_graphics::draw_target::DrawTarget<
                Color = embedded_graphics::pixelcolor::Rgb565,
            > + chimera_hal::ChimeraDisplay,
    {
        self.render_dirty_with_audio(display, perf, None, scope)
    }
}

/// What a reverb panel's cells read beyond their own values: HALL's plate
/// zone (the SIZE cell's `PLATE`) and the PRE-DLY it plays there, which a
/// SIZE CC moves while REV › MORE shows only PRE-DLY's stored knob; and
/// the clock a synced cell's note reads. 0 on any other page. Bits 0–15
/// PRE-DLY, 16 the plate, 17–40 the clock (`rev_clock_key`).
pub(super) fn rev_text_key(f: &renderer::Frame) -> u64 {
    if !is_rev_page(f) {
        return 0;
    }
    let pre = crate::dsp::reverb::plate_pull(&f.fx.reverb).predelay;
    region::quantize(pre) as u64 | (f.ctx.plate as u64) << 16 | (rev_clock_key(f) as u64) << 17
}

/// The matrix's inert columns and the amount's printed value, as one key.
pub(super) fn matrix_inert(f: &renderer::Frame, r: &renderer::Renderer) -> u32 {
    region::fold_keys(renderer::inert(f).into(), &[r.amount_key()])
}

/// The tempo and fold a synced reverb cell reads (`meter::clock_word`);
/// 0 off the reverb's pages.
pub(super) fn rev_clock_key(f: &renderer::Frame) -> u32 {
    if !is_rev_page(f) {
        return 0;
    }
    let (t, fold) = f.rev_clock;
    crate::meter::clock_word(t, fold)
}

pub(super) fn is_rev_page(f: &renderer::Frame) -> bool {
    (0..f.def.params.len()).any(|i| view::is_reverb_panel(f.def, i))
}
