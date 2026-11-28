// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::{ALL_ENCODERS, ButtonId, Controls};

use crate::addr::BlockRef;
use crate::dsp::algo::engine::{FormantView, FormantViews};
use crate::instrument::AudioShared;
use crate::orbit::chords::ScaleKind;
use crate::orbit::runner::{OrbitShared, OrbitView};
use crate::orbit::scene::{OrbitSong, Refused, SceneIdx, SceneSave};
use crate::project::{Confirmed, Line, Project, SceneSlot};

use super::UiState;
use super::block_def::slot_addr;
use super::blocks::UiBlocks;
use super::nav::{OrbitAct, Step};
use super::settings::Ask;
use super::settings::prompt;
use super::view::View;
use super::{busy, hold, orbit, part_page, view};

impl UiState {
    /// ORBIT's frame: its keys, stepped as `OrbitKey`s, then its encoders
    /// on the page's param cells. Its acts run in `OrbitUi::act`.
    pub(super) fn orbit_input(&mut self, c: &impl Controls, p: hold::Presses) {
        let keys = self.orbit_keys(c, p);
        if self.orbit_learn(c, &keys) {
            return;
        }
        for k in keys.into_iter().flatten() {
            if self.job.is_some() || self.modal.is_some() {
                return;
            }
            let cx = self.cx();
            match self.loc.step_orbit(k, &cx, &mut self.recall) {
                Step::Go(to) => self.go(to),
                Step::Orbit(a) => match a {
                    OrbitAct::PlayStop => self.orbit.play_stop(),
                    OrbitAct::Mute(r) => orbit::OrbitUi::mute(r, &mut self.project),
                    OrbitAct::SaveTo => self.save_scene_to(),
                },
                _ => {}
            }
        }
        if self.learn_turns(c) {
            return;
        }
        let (def, ctx) = (self.page_def(), self.ctx());
        let shift = c.edges(ButtonId::Mix).down;
        let custom = |p: &Project| p.orbit().live().chords.scale == ScaleKind::Custom;
        let was_custom = custom(&self.project);
        for (i, &enc) in ALL_ENCODERS.iter().enumerate() {
            let delta = c.encoder_delta(enc);
            let v = view::view(def, i, &ctx);
            if delta == 0 || v == View::Empty {
                continue;
            }
            self.focus.touch(def.id, i);
            if let View::Orbit(cell) = v {
                let song = self.project.orbit_mut();
                let mut ring = ctx.ring;
                cell.turn(delta, shift, song, &mut self.orbit, &mut ring);
                // RING picks another ring: a move, on the same page.
                if ring != ctx.ring
                    && let Some(o) = self.loc.orbit()
                {
                    self.go(o.with_ring(ring).into());
                }
                continue;
            }
            // Dimmed: BPM under a MIDI clock.
            if view::is_dimmed(&v, &self.project.part(self.active_part).sound, &ctx) {
                continue;
            }
            // A scene's param: on `live` and its slot alike (ADR 0083).
            if let Some(a) = slot_addr(def, i, &ctx)
                && matches!(a.block, BlockRef::OrbitChords | BlockRef::OrbitRing(_))
            {
                self.project.orbit_mut().turn(a, delta, shift);
                self.cc_hand(self.active_part, a);
                continue;
            }
            let params = &mut UiBlocks {
                project: &mut self.project,
                part: self.active_part,
                theme: &mut self.theme,
                midi: &mut self.midi,
                random: &mut self.random,
            };
            if shift {
                part_page::snap_under(def, i, delta, params, &ctx);
            } else {
                part_page::apply_under(def, i, delta, params, &ctx, &mut self.sel_op);
            }
            if let Some(a) = slot_addr(def, i, &ctx) {
                self.cc_hand(self.active_part, a);
            }
        }
        // SEGS shrunk under an armed segment drops the capture.
        self.orbit.fit(&self.project.orbit().live().chords);
        // SCALE turned to CUSTOM opens its circle; a toggle on it stays.
        if !was_custom
            && custom(&self.project)
            && let Some(o) = self.loc.orbit()
            && o != o.custom()
        {
            self.go(o.custom().into());
        }
    }

    /// The UI's own part of a publish: SETTINGS > TUNING, MIDI CONFIG ›
    /// MPE's zones (ADR 0252), and nothing for a Part whose SOURCE sits on
    /// a card row it hasn't loaded, as its cell reads (private #742).
    pub fn publish_ui(&self, out: &mut AudioShared) {
        out.tune = self.midi.tune;
        out.mpe = self.midi.mpe;
        if let Some(p) = self.src.on_card() {
            out.parts[p.index()].source = None;
        }
    }

    /// ORBIT's settings for the audio thread, into a slot of its triple
    /// buffer, in the same publish as the Parts.
    pub fn publish_orbit(&self, out: &mut OrbitShared) {
        self.orbit
            .publish(self.project.orbit(), self.midi.sync, out);
    }

    /// SETTINGS › ORBIT's CLEAR or RELOAD, answered: `act` on the song;
    /// a re-landing it queues goes to the runner as a switch.
    pub(super) fn relanding(
        &mut self,
        act: impl FnOnce(&mut OrbitSong) -> Result<(), Refused>,
    ) -> Result<(), Refused> {
        let song = self.project.orbit_mut();
        act(song)?;
        if song.queued().is_some() {
            self.orbit.issue_scene(song);
        }
        Ok(())
    }

    /// ORBIT's edits and commands into the log, ready for the publish:
    /// the end of every frame's input (ADR 0082).
    pub fn flush_orbit(&mut self) {
        self.orbit.flush(&mut self.project);
    }

    /// The runner's latest view, each loop before `handle_input`: a
    /// capture taken into the song, the view kept for the pages, its drift
    /// absorbed into the project once a loop.
    pub fn set_orbit_view(&mut self, v: &OrbitView) {
        self.orbit.sync(v, &mut self.project);
    }

    /// The audio's latest formant views: the edited Part's is kept.
    pub fn set_formant_views(&mut self, v: &FormantViews) {
        self.formant = v[self.active_part.index()];
    }

    /// What an OP page's band draws from: the edited Part's newest voice.
    pub fn formant_view(&self) -> &FormantView {
        &self.formant
    }

    /// The front-panel LED: lit on ORBIT's beat, off when it is stopped.
    pub fn led(&self) -> bool {
        self.led.on()
    }

    /// EDIT on SCN: `live` to SAVE's slot.
    fn save_scene_to(&mut self) {
        self.save_scene_in(self.orbit.save_slot(self.project.orbit()));
    }

    /// `live` to slot `n`, at once over the playing or a neutral one; over
    /// another saved scene, SAVE OVER asks.
    pub(super) fn save_scene_in(&mut self, n: SceneIdx) {
        match self.project.orbit_mut().save_to(n) {
            Ok(SceneSave::Saved(n)) => self.scene_saved(n),
            Ok(SceneSave::Ask(a)) => self.ask(Ask::SaveSceneOver(a, prompt::Choice::new())),
            Err(e) => self.error(Line::new(prompt::scene_refused(e))),
        }
    }

    /// A scene prompt answered yes: `act` on the slot it asked about, a
    /// refusal toasted.
    pub(super) fn scene_answered(
        &mut self,
        yes: Confirmed<SceneSlot>,
        act: impl FnOnce(&mut Self, Confirmed<SceneSlot>) -> Result<(), Refused>,
    ) {
        if let Err(e) = act(self, yes) {
            self.error(Line::new(prompt::scene_refused(e)));
        }
    }

    pub(super) fn scene_saved(&mut self, n: SceneIdx) {
        self.toast.show(busy::Toast {
            text: prompt::scene_saved(n),
            ms: busy::Toast::SAVED_MS,
        });
    }

    /// ORBIT's transport and what the pages draw of it.
    pub fn orbit(&self) -> &orbit::OrbitUi {
        &self.orbit
    }
}
