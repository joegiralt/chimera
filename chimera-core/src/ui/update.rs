// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::modulator::{EnvSlot, EnvType, LfoSlot, LfoType};
use crate::modulation::{MAX_MOD_SOURCES, ModSource};

use super::UiState;
use super::block_def::VizType;
use super::block_def::slot_addr;
use super::{animation, block_def, led, notes, part_meter, theme};

impl UiState {
    /// Advance animations one frame: a `Pacer`'s, at `UI_FPS`.
    pub fn update(&mut self, _: animation::UiTick) {
        self.order_pages();
        self.saver_frames = self.saver_frames.saturating_add(1);
        self.saver_drawn |= self.idle.asleep();
        // A streamed source's heads follow its Part's turns (spec § 5.6).
        if !self.lib.busy() {
            self.src.tick(&mut self.project);
        }
        // A pending source hole closes when nothing above it sounds; never
        // under a load staging in the gap.
        // Nor under a library load's staging or scratch.
        if !self.src.holds_gap() && !self.lib.busy() {
            self.project.sources_pass();
        }
        self.refresh_status();
        self.clock.tick();
        self.project.fade_pad_lights(animation::FRAME);
        // Every Part's, so a Part not shown never keeps a stale clip.
        for (h, m) in self.clip.iter_mut().zip(&crate::meter::FILTER_CLIP) {
            h.step(m.take().get(), animation::FRAME_MS as u16);
        }
        // MIXER › PRT's meters (ADR 0293): bank 2's, measured while shown.
        let shown = match self.page_def().viz {
            VizType::MixerLevels | VizType::SmartEq(block_def::SmartScope::Part)
                if self.loc.on_mixer() =>
            {
                part_meter::Shown::On {
                    parts: self.project.perf().parts(),
                    at: self.active_part,
                    zones: self.midi.mpe,
                    dt: part_meter::Ms(animation::FRAME_MS as u16),
                }
            }
            _ => part_meter::Shown::Off,
        };
        let meters = &mut self.meters;
        crate::bank2::ui_door(|d| d.meters(part_meter::Ask::Frame(meters, shown)));
        self.live = crate::meter::sounding_parts();
        let at = self.active_part;
        self.strip_pass();
        self.heads = self.heads_from.read(at.index());
        self.lfo_pass();
        // PIT's tuner (ADR 0201): bank 2's pass; closed, the corner stays empty.
        crate::bank2::ui_door(|d| d.pit(self));

        // Read base param values
        let def = self.page_def();
        let mut values = self.display_values();
        // Set values, before any modulation offset.
        for (a, &v) in self.renderer.set.iter_mut().zip(values.iter()) {
            a.set_target(v);
            a.update();
        }
        let ctx = self.ctx();
        self.matrix_state.set_tape(ctx.tape);
        self.matrix_state.set_fx(ctx.fx);
        let sound = &self.project.part(at).sound;

        // Apply mod offsets for display — makes vizzes animate with modulation;
        // the bars draw the set values (ADR 0351).
        // Skip the LFO tick entirely when no modulation is active.
        if !sound.mod_state.is_empty() {
            // The display LFO ticks once per UI frame. `process` steps its
            // phase by rate · BLOCK_SIZE / sample_rate, so a sample rate of
            // BLOCK_SIZE · UI_FPS steps it by rate / UI_FPS: real time.
            use animation::UI_FPS;
            let p = &sound.params;
            let mut mod_sources = [0.0f32; MAX_MOD_SOURCES];
            // Spec § UI: an A slot stands in with its SUS, a B slot with ½;
            // each CLASSIC LFO its own display LFO, a FUNC LFO 0; VEL 1; NOTE 0.
            for s in EnvSlot::ALL {
                let e = &p.envelopes[s.index()];
                mod_sources[ModSource::of_env(s).index()] = match e.env_type {
                    EnvType::A => e.sustain,
                    EnvType::B => 0.5,
                };
            }
            for s in LfoSlot::ALL {
                let l = &p.lfos[s.index()];
                // FUNC is not run: its stand-in is 0, whatever the rate.
                if l.lfo_type == LfoType::Classic {
                    mod_sources[ModSource::of_lfo(s).index()] = self.display_lfos[s.index()]
                        .run_block(l, chimera_hal::BLOCK_SIZE as u32 * UI_FPS);
                }
            }
            mod_sources[ModSource::Vel.index()] = 1.0;

            // Apply offsets to the 6 display values
            for (i, value) in values.iter_mut().enumerate() {
                let Some(addr) = slot_addr(def, i, &ctx) else {
                    continue;
                };
                let offset = sound.mod_state.offset_for(addr, &mod_sources);
                if offset != 0.0
                    && let Some(spec) = addr.spec()
                {
                    *value = spec.offset_normalized(*value, offset);
                }
                // An ENV A stage moves by the TIME or LEVEL it primes (private #149).
                let mut stage = None;
                crate::bank2::ui_door(|u| {
                    u.notes(notes::Ask::Stage {
                        addr,
                        value: *value,
                        sound,
                        sources: &mod_sources,
                        out: &mut stage,
                    })
                });
                if let Some(v) = stage {
                    *value = v;
                }
            }
        }

        // Feed modulated values to the animator
        for (a, &v) in self.renderer.anim.iter_mut().zip(values.iter()) {
            a.set_target(v);
            a.update();
        }
        // A glyph's params off the page ease too (private #284).
        crate::bank2::ui_door(|u| {
            u.notes(notes::Ask::Ease {
                lanes: &mut self.renderer.lanes,
                perf: self.project.perf(),
                part: self.active_part,
            })
        });

        // Animate branch scroll for dungeon map sub-pages.
        // Ensure the active row's bottom edge (y + LINE_HEIGHT) is on screen.
        // scroll_px = max(0, BRANCH_START_Y + (sub_page+1)*LINE_HEIGHT - SCREEN_HEIGHT)
        let sub = self.loc.page(&self.cx()).map_or(0, |(_, at)| at.sub());
        let needed_bottom = theme::BRANCH_START_Y + (sub as i32 + 1) * theme::BRANCH_LINE_HEIGHT;
        let overflow = needed_bottom - chimera_hal::SCREEN_HEIGHT as i32;
        let target_scroll = if overflow > 0 {
            overflow as f32 / theme::BRANCH_LINE_HEIGHT as f32
        } else {
            0.0
        };
        self.renderer.branch_scroll.set_target(target_scroll);
        self.renderer.branch_scroll.update();

        let pulse = self.orbit.tick();
        self.led = if self.orbit.status.running {
            self.led.step(pulse)
        } else {
            led::Led::OFF
        };

        // CUSTOM's cursor eases the short way round, and comes back into
        // one turn once it rests.
        self.renderer
            .orbit_cursor
            .ease_round(self.orbit.cursor as f32, 12.0);
    }
}
